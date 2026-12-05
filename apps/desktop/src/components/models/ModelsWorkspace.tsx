import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  ArrowDownUp,
  BadgeCheck,
  Box,
  Check,
  ChevronDown,
  ChevronUp,
  Download,
  ExternalLink,
  FolderOpen,
  Heart,
  MoreVertical,
  Pin,
  PinOff,
  Play,
  Plus,
  RefreshCw,
  Search,
  Server,
  SlidersHorizontal,
  Sparkles,
  Square,
  Terminal,
  Trash2,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  HfDownloadProgressSchema,
  HfDownloadSettingsSchema,
  HfModelDetailSchema,
  HfModelSummarySchema,
  HfSupportedFormatsSchema,
  LlamaModelConfigSchema,
  LlamaSlotStatusSchema,
  LocalModelRecordSchema,
  type HardwareTelemetry,
  type HfDownloadProgress,
  type HfDownloadSettings,
  type HfDownloadTransport,
  type HfFormatFilter,
  type HfModelDetail,
  type HfModelSummary,
  type HfQuantizationOption,
  type HfSortOption,
  type HfSupportedFormats,
  type LlamaModelConfig,
  type LlamaModelConfigInput,
  type LlamaSlotStatus,
  type LocalModelRecord,
} from '@myagent/shared';
import { ModelDetailPane } from './ModelDetailPane';
import { isActiveDownload, ModelDownloadsPanel } from './ModelDownloadsPanel';
import {
  CONTEXT_STOPS,
  DEFAULT_MODEL_FILTERS,
  ModelFiltersPopover,
  PARAM_STOPS,
  type ModelFilterState,
} from './ModelFiltersPopover';
import { ModelRunSettingsModal, type RunSettingsTarget } from './ModelRunSettingsModal';
import {
  formatBytes,
  formatCompactCount,
  formatRelativeTime,
  getAuthorAccent,
  getCompatibleModulesForCapabilities,
  inferCapabilitiesFromRole,
  inferRoleFromCapabilities,
  inferTargetTabFromCapabilities,
} from './modelUiHelpers';

const SORT_OPTIONS: readonly HfSortOption[] = [
  'latest',
  'newest',
  'trending',
  'downloads',
  'updated',
  'likes',
];

const TRANSPORT_OPTIONS: readonly HfDownloadTransport[] = ['auto', 'http', 'xet'];

export interface FocusModelRequest {
  repoId: string;
  quantId: string | null;
  preferOnDevice?: boolean;
  nonce: number;
}

interface ModelsWorkspaceProps {
  telemetry?: HardwareTelemetry | null;
  onNavigateTab?: (tabId: string) => void;
  downloads?: HfDownloadProgress[];
  completedDownloadSeq?: number;
  focusModelRequest?: FocusModelRequest | null;
  onStartDownload?: (repoId: string, quantId: string) => Promise<HfDownloadProgress | null>;
  onPauseDownload?: (downloadId: string | null) => Promise<void>;
  onCancelDownload?: (downloadId: string | null) => Promise<void>;
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function buildLocalDetailFallback(variants: LocalModelRecord[]): HfModelDetail {
  const local = variants[0]!;
  const totalSize = variants.reduce((sum, v) => sum + v.sizeBytes, 0);
  return {
    summary: {
      id: local.repoId,
      repoName: local.repoName,
      author: local.author,
      verifiedAuthor: local.verifiedAuthor,
      pipelineTag: local.pipelineTag,
      capabilities: local.capabilities,
      formats: [local.format],
      baseModel: local.baseModel,
      likes: 0,
      downloads: 0,
      lastModified: local.updatedAt,
      createdAt: local.createdAt,
      paramsBillions: local.paramsBillions,
      contextLength: local.contextLength,
      license: local.license,
      isGated: false,
      isPrivate: false,
      onDevice: true,
      isPinned: variants.some((v) => v.isPinned),
      localSizeBytes: totalSize,
    },
    quantizations: variants.map((v) => ({
      id: v.quantTag,
      filename: v.localPath.split(/[\\/]/).pop() ?? v.localPath,
      quantTag: v.quantTag,
      format: v.format,
      sizeBytes: v.sizeBytes,
      partFilenames: v.partPaths.length > 0 ? v.partPaths : [v.localPath],
      partCount: Math.max(1, v.partPaths.length),
      sha256: v.sha256,
      vramEstimateGb: Number(((v.sizeBytes / 1024 ** 3) * 1.15).toFixed(2)),
      ramEstimateGb: Number(((v.sizeBytes / 1024 ** 3) * 1.25).toFixed(2)),
      fitStatus: 'fits_vram',
      onDevice: true,
      localPath: v.localPath,
      mmprojFilename: v.mmprojPath,
    })),
    readmeMarkdown: '',
    defaultQuantId: local.quantTag,
  };
}

export function ModelsWorkspace({
  telemetry,
  onNavigateTab,
  downloads: externalDownloads,
  completedDownloadSeq = 0,
  focusModelRequest = null,
  onStartDownload: externalStartDownload,
  onPauseDownload: externalPauseDownload,
  onCancelDownload: externalCancelDownload,
}: ModelsWorkspaceProps) {
  const { t } = useTranslation(['models', 'nav']);
  void telemetry;

  // Hub navigation & controls (Always Split View — no layout switcher!)
  const [hubTab, setHubTab] = useState<'discover' | 'on_device'>('discover');
  const [searchInput, setSearchInput] = useState('');
  const [debouncedSearch, setDebouncedSearch] = useState('');
  const [filters, setFilters] = useState<ModelFilterState>(DEFAULT_MODEL_FILTERS);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [formatFilter, setFormatFilter] = useState<HfFormatFilter>('recommended');
  const [formatMenuOpen, setFormatMenuOpen] = useState(false);
  const [sortOption, setSortOption] = useState<HfSortOption>('latest');
  const [sortMenuOpen, setSortMenuOpen] = useState(false);

  // Platform-supported formats & download settings (Auto / HTTP / Xet + folder)
  const [supportedFormats, setSupportedFormats] = useState<HfSupportedFormats>({
    os: 'windows',
    arch: 'x86_64',
    recommendedBackend: 'cuda',
    supportedBackends: ['cuda', 'vulkan', 'cpu'],
    formats: ['gguf'],
  });
  const [downloadSettings, setDownloadSettings] = useState<HfDownloadSettings>({
    transport: 'auto',
    modelsDir: '',
  });

  // Hub data
  const [discoverModels, setDiscoverModels] = useState<HfModelSummary[]>([]);
  const [localModels, setLocalModels] = useState<LocalModelRecord[]>([]);
  const [selectedRepoId, setSelectedRepoId] = useState<string | null>(null);
  const [selectedLocalId, setSelectedLocalId] = useState<string | null>(null);
  const [detail, setDetail] = useState<HfModelDetail | null>(null);
  const [selectedQuantId, setSelectedQuantId] = useState<string | null>(null);
  const [discoverLoading, setDiscoverLoading] = useState(false);
  const [detailLoading, setDetailLoading] = useState(false);
  const [fallbackDownloads, setFallbackDownloads] = useState<HfDownloadProgress[]>([]);
  const downloads = externalDownloads ?? fallbackDownloads;
  const preferredQuantRef = useRef<{ repoId: string; quantId: string } | null>(null);

  // On-device local import & context menu
  const [importOpen, setImportOpen] = useState(false);
  const [importPath, setImportPath] = useState('');
  const [openRowMenuId, setOpenRowMenuId] = useState<string | null>(null);

  // Run Settings Modal
  const [runTarget, setRunTarget] = useState<RunSettingsTarget | null>(null);

  // Active llama-server slots & configs (bottom panel)
  const [configs, setConfigs] = useState<LlamaModelConfig[]>([]);
  const [slots, setSlots] = useState<LlamaSlotStatus[]>([]);
  const [expandedLogs, setExpandedLogs] = useState<Record<string, boolean>>({});
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const filtersRef = useRef<HTMLDivElement | null>(null);
  const formatRef = useRef<HTMLDivElement | null>(null);
  const sortRef = useRef<HTMLDivElement | null>(null);
  const modelItemRefs = useRef<Map<string, HTMLElement>>(new Map());

  // Debounce search text
  useEffect(() => {
    const id = window.setTimeout(() => setDebouncedSearch(searchInput.trim()), 260);
    return () => window.clearTimeout(id);
  }, [searchInput]);

  // Close popovers on outside click
  useEffect(() => {
    const onPointerDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (filtersRef.current && !filtersRef.current.contains(target)) setFiltersOpen(false);
      if (formatRef.current && !formatRef.current.contains(target)) setFormatMenuOpen(false);
      if (sortRef.current && !sortRef.current.contains(target)) setSortMenuOpen(false);
    };
    window.addEventListener('mousedown', onPointerDown);
    return () => window.removeEventListener('mousedown', onPointerDown);
  }, []);

  const refreshSlotsAndConfigs = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [rawConfigs, rawSlots, rawLocals] = await Promise.all([
        invoke<LlamaModelConfig[]>('list_llama_model_configs'),
        invoke<LlamaSlotStatus[]>('list_llama_slots'),
        invoke<LocalModelRecord[]>('list_local_models'),
      ]);
      setConfigs(rawConfigs.map((c) => LlamaModelConfigSchema.parse(c)));
      setSlots(rawSlots.map((s) => LlamaSlotStatusSchema.parse(s)));
      setLocalModels(rawLocals.map((m) => LocalModelRecordSchema.parse(m)));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  // Initial load: supported formats, download settings, local models, slots
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    const init = async () => {
      try {
        const [rawFormats, rawDlSettings] = await Promise.all([
          invoke<HfSupportedFormats>('get_hf_supported_formats'),
          invoke<HfDownloadSettings>('get_hf_download_settings'),
        ]);
        if (!active) return;
        setSupportedFormats(HfSupportedFormatsSchema.parse(rawFormats));
        setDownloadSettings(HfDownloadSettingsSchema.parse(rawDlSettings));
        if (!externalDownloads) {
          const rawList = await invoke<HfDownloadProgress[]>('list_hf_downloads');
          if (!active) return;
          setFallbackDownloads(rawList.map((item) => HfDownloadProgressSchema.parse(item)));
        }
      } catch (err) {
        if (active) setError(err instanceof Error ? err.message : String(err));
      }
      await refreshSlotsAndConfigs();
    };
    void init();
    return () => {
      active = false;
    };
  }, [refreshSlotsAndConfigs, externalDownloads]);

  // Search Hugging Face models whenever filters/sort/format/search change
  const fetchDiscoverModels = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setDiscoverLoading(true);
    setError(null);
    try {
      const minParamsB = filters.minParamIdx > 0 ? PARAM_STOPS[filters.minParamIdx] : null;
      const maxParamsB =
        filters.maxParamIdx < PARAM_STOPS.length - 1 ? PARAM_STOPS[filters.maxParamIdx] : null;
      const minContextK = filters.minContextIdx > 0 ? CONTEXT_STOPS[filters.minContextIdx] : null;
      const maxContextK =
        filters.maxContextIdx < CONTEXT_STOPS.length - 1
          ? CONTEXT_STOPS[filters.maxContextIdx]
          : null;

      const raw = await invoke<HfModelSummary[]>('search_hf_models', {
        query: {
          search: debouncedSearch,
          capabilities: filters.capabilities,
          minParamsB,
          maxParamsB,
          minContextK,
          maxContextK,
          format: formatFilter,
          sort: sortOption,
          limit: 36,
        },
      });
      const parsed = raw.map((item) => HfModelSummarySchema.parse(item));
      setDiscoverModels(parsed);
      setSelectedRepoId((current) => {
        if (current && parsed.some((m) => m.id === current)) {
          return current;
        }
        return parsed[0]?.id ?? null;
      });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setDiscoverLoading(false);
    }
  }, [debouncedSearch, filters, formatFilter, sortOption]);

  useEffect(() => {
    if (hubTab === 'discover') {
      void fetchDiscoverModels();
    }
  }, [hubTab, fetchDiscoverModels]);

  // Load detail pane for selected Discover model or On Device model
  const loadModelDetail = useCallback(
    async (repoId: string, fallbackVariants?: LocalModelRecord[]) => {
      if (!isTauriRuntime()) return;
      if (repoId.startsWith('local/') && fallbackVariants && fallbackVariants.length > 0) {
        const localDet = buildLocalDetailFallback(fallbackVariants);
        setDetail(localDet);
        setSelectedQuantId(localDet.defaultQuantId);
        return;
      }
      setDetailLoading(true);
      try {
        const raw = await invoke<HfModelDetail>('get_hf_model_detail', { repoId });
        const parsed = HfModelDetailSchema.parse(raw);
        setDetail(parsed);
        const preferred = preferredQuantRef.current;
        if (preferred && preferred.repoId.toLowerCase() === repoId.toLowerCase()) {
          const matchingQuant = parsed.quantizations.find(
            (q) => q.id.toLowerCase() === preferred.quantId.toLowerCase(),
          );
          preferredQuantRef.current = null;
          setSelectedQuantId(
            matchingQuant?.id ?? parsed.defaultQuantId ?? parsed.quantizations[0]?.id ?? null,
          );
        } else {
          setSelectedQuantId(parsed.defaultQuantId ?? parsed.quantizations[0]?.id ?? null);
        }
      } catch (err) {
        if (fallbackVariants && fallbackVariants.length > 0) {
          const localDet = buildLocalDetailFallback(fallbackVariants);
          setDetail(localDet);
          setSelectedQuantId(localDet.defaultQuantId);
        } else {
          setError(err instanceof Error ? err.message : String(err));
        }
      } finally {
        setDetailLoading(false);
      }
    },
    [],
  );

  useEffect(() => {
    if (hubTab === 'discover' && selectedRepoId) {
      const localMatches = localModels.filter(
        (m) => m.repoId.toLowerCase() === selectedRepoId.toLowerCase(),
      );
      void loadModelDetail(selectedRepoId, localMatches);
    }
  }, [hubTab, selectedRepoId, loadModelDetail]);

  useEffect(() => {
    if (hubTab === 'on_device') {
      const activeLocal =
        localModels.find((m) => m.id === selectedLocalId) ?? localModels[0] ?? null;
      if (activeLocal) {
        if (activeLocal.id !== selectedLocalId) {
          setSelectedLocalId(activeLocal.id);
        }
        const variants = localModels.filter(
          (m) => m.repoId.toLowerCase() === activeLocal.repoId.toLowerCase(),
        );
        void loadModelDetail(activeLocal.repoId, variants);
      } else {
        setDetail(null);
      }
    }
  }, [hubTab, selectedLocalId, localModels, loadModelDetail]);

  // Refresh local models & currently open detail whenever a background download completes
  useEffect(() => {
    if (!isTauriRuntime() || completedDownloadSeq === 0) return;
    let active = true;
    const syncAfterComplete = async () => {
      await refreshSlotsAndConfigs();
      if (!active) return;
      if (hubTab === 'discover' && selectedRepoId) {
        await loadModelDetail(selectedRepoId);
      }
    };
    void syncAfterComplete();
    return () => {
      active = false;
    };
  }, [completedDownloadSeq, refreshSlotsAndConfigs, hubTab, selectedRepoId, loadModelDetail]);

  // Jump directly to a downloading or newly-completed model (from Downloads Panel or Toast)
  const handleJumpToModel = useCallback(
    (repoId: string, quantId: string | null, preferOnDevice = false) => {
      if (quantId) {
        preferredQuantRef.current = { repoId, quantId };
      }
      const localMatches = localModels.filter(
        (m) => m.repoId.toLowerCase() === repoId.toLowerCase(),
      );
      if (preferOnDevice && localMatches.length > 0) {
        setHubTab('on_device');
        const exactMatch =
          (quantId
            ? localMatches.find((m) => m.quantTag.toLowerCase() === quantId.toLowerCase())
            : null) ?? localMatches[0]!;
        setSelectedLocalId(exactMatch.id);
        void loadModelDetail(repoId, localMatches);
        return;
      }
      setHubTab('discover');
      setSelectedRepoId(repoId);
      void loadModelDetail(repoId, localMatches);
    },
    [localModels, loadModelDetail],
  );

  useEffect(() => {
    if (!focusModelRequest) return;
    handleJumpToModel(
      focusModelRequest.repoId,
      focusModelRequest.quantId,
      Boolean(focusModelRequest.preferOnDevice),
    );
  }, [focusModelRequest, handleJumpToModel]);

  // Poll running llama-server slots every 3s
  useEffect(() => {
    if (!isTauriRuntime()) return;
    if (!slots.some((s) => s.state === 'running' || s.state === 'starting')) return;
    const id = window.setInterval(() => {
      void refreshSlotsAndConfigs();
    }, 3000);
    return () => window.clearInterval(id);
  }, [slots, refreshSlotsAndConfigs]);

  // Available format dropdown entries (strictly filtered by backend OS/arch capabilities!)
  const formatDropdownItems = useMemo(() => {
    const items: { id: HfFormatFilter; dotClass?: string }[] = [
      { id: 'all' },
      { id: 'recommended' },
    ];
    if (supportedFormats.formats.includes('gguf')) {
      items.push({ id: 'gguf', dotClass: 'bg-sky-400' });
    }
    if (supportedFormats.formats.includes('mlx')) {
      items.push({ id: 'mlx', dotClass: 'bg-amber-400' });
    }
    return items;
  }, [supportedFormats]);

  const activeFilterCount =
    filters.capabilities.length +
    (filters.minParamIdx > 0 || filters.maxParamIdx < PARAM_STOPS.length - 1 ? 1 : 0) +
    (filters.minContextIdx > 0 || filters.maxContextIdx < CONTEXT_STOPS.length - 1 ? 1 : 0);

  // Filtered On-Device list (matches search, capabilities, parameters & context range)
  const filteredLocalModels = useMemo(() => {
    const q = debouncedSearch.toLowerCase();
    const minP = filters.minParamIdx > 0 ? (PARAM_STOPS[filters.minParamIdx] ?? null) : null;
    const maxP =
      filters.maxParamIdx < PARAM_STOPS.length - 1
        ? (PARAM_STOPS[filters.maxParamIdx] ?? null)
        : null;
    const minC = filters.minContextIdx > 0 ? (CONTEXT_STOPS[filters.minContextIdx] ?? null) : null;
    const maxC =
      filters.maxContextIdx < CONTEXT_STOPS.length - 1
        ? (CONTEXT_STOPS[filters.maxContextIdx] ?? null)
        : null;
    const wantsReasoning = filters.capabilities.includes('reasoning');
    const selectedModalities = filters.capabilities.filter((c) => c !== 'reasoning');

    const matched = localModels.filter((m) => {
      if (
        q &&
        !m.repoName.toLowerCase().includes(q) &&
        !m.author.toLowerCase().includes(q) &&
        !m.quantTag.toLowerCase().includes(q)
      ) {
        return false;
      }
      if (wantsReasoning && !m.capabilities.includes('reasoning')) {
        return false;
      }
      if (
        selectedModalities.length > 0 &&
        !selectedModalities.some((cap) => m.capabilities.includes(cap))
      ) {
        return false;
      }
      if (minP !== null || maxP !== null) {
        if (m.paramsBillions === null) return false;
        if (minP !== null && m.paramsBillions < minP) return false;
        if (maxP !== null && m.paramsBillions > maxP) return false;
      }
      if (minC !== null || maxC !== null) {
        if (m.contextLength === null) return false;
        const ctxK = m.contextLength / 1024;
        if (minC !== null && ctxK < minC) return false;
        if (maxC !== null && ctxK > maxC) return false;
      }
      return true;
    });

    // Group multiple downloaded quantizations of the same HF repository into one On-Device entry
    // with combined disk size (just like Unsloth Desktop's On Device view).
    const grouped = new Map<string, LocalModelRecord>();
    for (const item of matched) {
      const key = item.repoId.toLowerCase();
      const existing = grouped.get(key);
      if (!existing) {
        grouped.set(key, { ...item });
      } else {
        existing.sizeBytes += item.sizeBytes;
        existing.isPinned = existing.isPinned || item.isPinned;
      }
    }
    return Array.from(grouped.values());
  }, [localModels, debouncedSearch, filters]);

  const pinnedLocals = useMemo(
    () => filteredLocalModels.filter((m) => m.isPinned),
    [filteredLocalModels],
  );
  const unpinnedLocals = useMemo(
    () => filteredLocalModels.filter((m) => !m.isPinned),
    [filteredLocalModels],
  );
  const orderedLocalModels = useMemo(
    () => [...pinnedLocals, ...unpinnedLocals],
    [pinnedLocals, unpinnedLocals],
  );

  // Keyboard ArrowUp / ArrowDown / Home / End navigation for model list selection
  // (mouse wheel scrolls the list container natively without changing selection)
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        runTarget !== null ||
        filtersOpen ||
        formatMenuOpen ||
        sortMenuOpen ||
        openRowMenuId !== null
      ) {
        return;
      }

      if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) {
        return;
      }

      const targetEl = event.target as HTMLElement | null;
      if (targetEl) {
        const tag = targetEl.tagName;
        if (
          tag === 'INPUT' ||
          tag === 'TEXTAREA' ||
          tag === 'SELECT' ||
          targetEl.isContentEditable ||
          targetEl.closest('[role="dialog"]') !== null
        ) {
          return;
        }
      }

      const focusAndReveal = (itemId: string) => {
        const el = modelItemRefs.current.get(itemId);
        if (!el) return;
        const focusTarget =
          el instanceof HTMLButtonElement ? el : el.querySelector<HTMLButtonElement>('button');
        focusTarget?.focus({ preventScroll: true });
        el.scrollIntoView({ block: 'nearest' });
      };

      if (hubTab === 'discover') {
        if (discoverModels.length === 0) return;
        const currentIdx = discoverModels.findIndex((m) => m.id === selectedRepoId);
        let nextIdx = currentIdx;
        if (event.key === 'ArrowDown') {
          nextIdx = currentIdx < 0 ? 0 : Math.min(discoverModels.length - 1, currentIdx + 1);
        } else if (event.key === 'ArrowUp') {
          nextIdx = currentIdx <= 0 ? 0 : currentIdx - 1;
        } else if (event.key === 'Home') {
          nextIdx = 0;
        } else if (event.key === 'End') {
          nextIdx = discoverModels.length - 1;
        }
        const nextModel = discoverModels[nextIdx];
        if (!nextModel) return;
        event.preventDefault();
        if (nextModel.id !== selectedRepoId) {
          setSelectedRepoId(nextModel.id);
        }
        focusAndReveal(nextModel.id);
      } else {
        if (orderedLocalModels.length === 0) return;
        const currentIdx = orderedLocalModels.findIndex((m) => m.id === selectedLocalId);
        let nextIdx = currentIdx;
        if (event.key === 'ArrowDown') {
          nextIdx = currentIdx < 0 ? 0 : Math.min(orderedLocalModels.length - 1, currentIdx + 1);
        } else if (event.key === 'ArrowUp') {
          nextIdx = currentIdx <= 0 ? 0 : currentIdx - 1;
        } else if (event.key === 'Home') {
          nextIdx = 0;
        } else if (event.key === 'End') {
          nextIdx = orderedLocalModels.length - 1;
        }
        const nextModel = orderedLocalModels[nextIdx];
        if (!nextModel) return;
        event.preventDefault();
        if (nextModel.id !== selectedLocalId) {
          setSelectedLocalId(nextModel.id);
        }
        focusAndReveal(nextModel.id);
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    hubTab,
    discoverModels,
    orderedLocalModels,
    selectedRepoId,
    selectedLocalId,
    runTarget,
    filtersOpen,
    formatMenuOpen,
    sortMenuOpen,
    openRowMenuId,
  ]);

  // Handlers
  const handleChangeTransport = async (transport: HfDownloadTransport) => {
    if (!isTauriRuntime()) return;
    try {
      const next = HfDownloadSettingsSchema.parse(
        await invoke<HfDownloadSettings>('set_hf_download_settings', {
          settings: { ...downloadSettings, transport },
        }),
      );
      setDownloadSettings(next);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleOpenModelsFolder = async () => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      await invoke<string>('open_models_directory');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleStartDownload = async (repoId: string, quantId: string) => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      const prog = externalStartDownload
        ? await externalStartDownload(repoId, quantId)
        : HfDownloadProgressSchema.parse(
            await invoke<HfDownloadProgress>('start_hf_download', { repoId, quantId }),
          );
      if (!externalDownloads) {
        const rawList = await invoke<HfDownloadProgress[]>('list_hf_downloads');
        setFallbackDownloads(rawList.map((item) => HfDownloadProgressSchema.parse(item)));
      }
      if (prog?.status === 'completed') {
        await refreshSlotsAndConfigs();
        await loadModelDetail(repoId);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handlePauseDownload = async (downloadId: string | null) => {
    if (!isTauriRuntime()) return;
    try {
      if (externalPauseDownload) {
        await externalPauseDownload(downloadId);
      } else {
        await invoke<HfDownloadProgress>('pause_hf_download', { downloadId });
        const rawList = await invoke<HfDownloadProgress[]>('list_hf_downloads');
        setFallbackDownloads(rawList.map((item) => HfDownloadProgressSchema.parse(item)));
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCancelDownload = async (downloadId: string | null) => {
    if (!isTauriRuntime()) return;
    try {
      if (externalCancelDownload) {
        await externalCancelDownload(downloadId);
      } else {
        await invoke<HfDownloadProgress>('cancel_hf_download', { downloadId });
        const rawList = await invoke<HfDownloadProgress[]>('list_hf_downloads');
        setFallbackDownloads(rawList.map((item) => HfDownloadProgressSchema.parse(item)));
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleTogglePin = async (localId: string, pinned: boolean) => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      await invoke<LocalModelRecord>('toggle_pin_local_model', { id: localId, pinned });
      await refreshSlotsAndConfigs();
      if (detail) {
        setDetail({ ...detail, summary: { ...detail.summary, isPinned: pinned } });
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleRevealInExplorer = async (path: string) => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      await invoke('reveal_model_in_explorer', { path });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDeleteLocal = async (localId: string) => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      await invoke('delete_local_model', { id: localId, deleteFiles: true });
      await refreshSlotsAndConfigs();
      if (hubTab === 'discover' && selectedRepoId) {
        await loadModelDetail(selectedRepoId);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleImportLocalGguf = async () => {
    const trimmed = importPath.trim();
    if (!trimmed || !isTauriRuntime()) return;
    setError(null);
    setBusyAction('import');
    try {
      const rec = LocalModelRecordSchema.parse(
        await invoke<LocalModelRecord>('import_local_gguf_model', { filePath: trimmed }),
      );
      setImportPath('');
      setImportOpen(false);
      await refreshSlotsAndConfigs();
      setHubTab('on_device');
      setSelectedLocalId(rec.id);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const openRunSettingsForQuant = (modelDetail: HfModelDetail, quant: HfQuantizationOption) => {
    const matchingLocal = localModels.find(
      (m) =>
        m.repoId.toLowerCase() === modelDetail.summary.id.toLowerCase() &&
        m.quantTag.toLowerCase() === quant.quantTag.toLowerCase(),
    );
    const modelPath = quant.localPath ?? matchingLocal?.localPath ?? '';
    const existingPreset = configs.find(
      (c) =>
        c.modelPath === modelPath ||
        (c.repoId === modelDetail.summary.id && c.quantTag === quant.quantTag),
    );
    const inferredRole = inferRoleFromCapabilities(modelDetail.summary.capabilities);
    const inferredTab = inferTargetTabFromCapabilities(modelDetail.summary.capabilities);
    const compatibleModules = getCompatibleModulesForCapabilities(modelDetail.summary.capabilities);
    const defaultCtx = Math.min(modelDetail.summary.contextLength ?? 32768, 32768);

    const initialConfig: LlamaModelConfigInput = existingPreset
      ? { ...existingPreset }
      : {
          id: null,
          name: `${modelDetail.summary.repoName} (${quant.quantTag})`,
          role: inferredRole,
          modelPath,
          backend: 'auto',
          ctxSize: defaultCtx,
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
          repoId: modelDetail.summary.id,
          quantTag: quant.quantTag,
          vramBudgetPct: 95,
          gpuMemoryMode: 'default',
          visionEnabled:
            modelDetail.summary.capabilities.includes('vision') ||
            Boolean(matchingLocal?.mmprojPath),
          mmprojPath: matchingLocal?.mmprojPath ?? null,
          speculativeDecoding: 'off',
          batchSize: null,
          ubatchSize: null,
          tensorParallelism: false,
          reasoningBudget: null,
          reasoningBudgetMessage: null,
          mmapMode: 'auto',
          checkpoints: null,
          cacheRamMb: null,
          extraArgs: null,
          alwaysLoadWithSettings: true,
          targetTab: inferredTab,
          assignedModules: [compatibleModules[0] ?? 'chats'],
        };

    setRunTarget({
      title: modelDetail.summary.repoName,
      quantTag: quant.quantTag,
      capabilities: modelDetail.summary.capabilities,
      supportedBackends: supportedFormats.supportedBackends,
      modelSizeBytes: quant.sizeBytes || matchingLocal?.sizeBytes || 4 * 1024 ** 3,
      paramsBillions: modelDetail.summary.paramsBillions,
      defaultContextLength: modelDetail.summary.contextLength ?? 32768,
      initialConfig,
      savedPresets: configs,
    });
  };

  const openRunSettingsForExistingConfig = (cfg: LlamaModelConfig) => {
    const matchingLocal = localModels.find((m) => m.localPath === cfg.modelPath);
    setRunTarget({
      title: cfg.name,
      quantTag: cfg.quantTag ?? null,
      capabilities: matchingLocal?.capabilities ?? inferCapabilitiesFromRole(cfg.role),
      supportedBackends: supportedFormats.supportedBackends,
      modelSizeBytes: matchingLocal?.sizeBytes ?? 4 * 1024 ** 3,
      paramsBillions: matchingLocal?.paramsBillions ?? null,
      defaultContextLength: matchingLocal?.contextLength ?? cfg.ctxSize,
      initialConfig: { ...cfg },
      savedPresets: configs,
    });
  };

  const handleSaveRunSettings = async (input: LlamaModelConfigInput) => {
    if (!isTauriRuntime()) return;
    setBusyAction('save-run');
    setError(null);
    try {
      await invoke<LlamaModelConfig>('upsert_llama_model_config', { input });
      await refreshSlotsAndConfigs();
      setRunTarget(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const handleLoadModelAndNavigate = async (input: LlamaModelConfigInput) => {
    if (!isTauriRuntime()) return;
    setBusyAction('load-model');
    setError(null);
    try {
      const saved = LlamaModelConfigSchema.parse(
        await invoke<LlamaModelConfig>('upsert_llama_model_config', { input }),
      );
      // Start llama-server slot for llama.cpp-runnable roles
      await invoke<LlamaSlotStatus>('start_llama_slot', { configId: saved.id });
      await refreshSlotsAndConfigs();
      setRunTarget(null);
      const targetTab = saved.targetTab;
      if (targetTab && targetTab !== 'models' && onNavigateTab) {
        onNavigateTab(targetTab);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const handleStartSlot = async (configId: string) => {
    if (!isTauriRuntime()) return;
    setBusyAction(`start:${configId}`);
    setError(null);
    try {
      await invoke<LlamaSlotStatus>('start_llama_slot', { configId });
      await refreshSlotsAndConfigs();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const handleStopSlot = async (configId: string) => {
    if (!isTauriRuntime()) return;
    setBusyAction(`stop:${configId}`);
    setError(null);
    try {
      await invoke<boolean>('stop_llama_slot', { configId });
      await refreshSlotsAndConfigs();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const handleStopAll = async () => {
    if (!isTauriRuntime()) return;
    setBusyAction('stop-all');
    setError(null);
    try {
      await invoke<number>('stop_all_llama_slots');
      await refreshSlotsAndConfigs();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const handleDeleteConfig = async (configId: string) => {
    if (!isTauriRuntime()) return;
    setBusyAction(`delete:${configId}`);
    setError(null);
    try {
      await invoke('delete_llama_model_config', { configId });
      await refreshSlotsAndConfigs();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const activeLocalForDetail = useMemo(() => {
    if (!detail) return null;
    const quantTag = selectedQuantId ?? detail.defaultQuantId;
    return (
      localModels.find(
        (m) =>
          m.repoId.toLowerCase() === detail.summary.id.toLowerCase() &&
          (!quantTag || m.quantTag.toLowerCase() === quantTag.toLowerCase()),
      ) ??
      localModels.find((m) => m.repoId.toLowerCase() === detail.summary.id.toLowerCase()) ??
      null
    );
  }, [detail, selectedQuantId, localModels]);

  const runningCount = slots.filter((s) => s.state === 'running').length;

  const renderLocalModelRow = (item: LocalModelRecord) => {
    const accent = getAuthorAccent(item.author);
    const selected = hubTab === 'on_device' && selectedLocalId === item.id;
    const menuOpen = openRowMenuId === item.id;

    return (
      <div
        key={item.id}
        ref={(el) => {
          if (el) {
            modelItemRefs.current.set(item.id, el);
          } else {
            modelItemRefs.current.delete(item.id);
          }
        }}
        role="option"
        aria-selected={selected}
        data-testid={`on-device-item-${item.repoName}`}
        className={`group relative flex items-center gap-3 rounded-xl border px-3 py-2.5 transition-colors ${
          selected
            ? 'border-indigo-500/50 bg-indigo-500/10 dark:border-indigo-500/40 dark:bg-indigo-500/15'
            : 'border-transparent hover:bg-zinc-100 dark:hover:bg-zinc-800/70'
        }`}
      >
        <button
          type="button"
          tabIndex={selected ? 0 : -1}
          onClick={() => setSelectedLocalId(item.id)}
          className="flex min-w-0 flex-1 items-center gap-3 rounded-lg text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400/80"
        >
          <div
            className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border text-xs font-bold ${accent.bg} ${accent.text}`}
          >
            {accent.initials}
          </div>
          <div className="min-w-0 flex-1">
            <div className="truncate text-sm font-medium text-zinc-900 dark:text-zinc-100">
              {item.repoName}
            </div>
            <div className="mt-0.5 flex flex-wrap items-center gap-1.5 text-[11px] text-zinc-500 dark:text-zinc-400">
              <span className="inline-flex items-center gap-0.5">
                {item.author}
                {item.verifiedAuthor && <BadgeCheck className="h-3 w-3 text-emerald-500" />}
              </span>
              <span>·</span>
              <span className="font-mono">{item.format.toUpperCase()}</span>
              {item.paramsBillions && (
                <>
                  <span>·</span>
                  <span className="font-mono">
                    {t('models:hub.paramsLabel', { value: item.paramsBillions })}
                  </span>
                </>
              )}
            </div>
          </div>
          <span className="inline-flex shrink-0 items-center gap-1 font-mono text-[11px] text-zinc-500 dark:text-zinc-400">
            <Box className="h-3 w-3" />
            {formatBytes(item.sizeBytes)}
          </span>
        </button>

        <div className="relative shrink-0">
          <button
            type="button"
            onClick={() => setOpenRowMenuId(menuOpen ? null : item.id)}
            aria-label={t('models:hub.actions.revealInExplorer')}
            data-testid={`local-row-menu-${item.repoName}`}
            className="rounded-lg p-1 text-zinc-400 hover:bg-zinc-200 hover:text-zinc-800 dark:hover:bg-zinc-700 dark:hover:text-zinc-100"
          >
            <MoreVertical className="h-4 w-4" />
          </button>

          {menuOpen && (
            <div
              data-testid={`local-row-dropdown-${item.repoName}`}
              className="absolute right-0 top-8 z-30 w-52 rounded-xl border border-zinc-200 bg-white p-1.5 shadow-xl dark:border-zinc-700 dark:bg-zinc-900"
            >
              <button
                type="button"
                onClick={() => {
                  void handleTogglePin(item.id, !item.isPinned);
                  setOpenRowMenuId(null);
                }}
                className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800"
              >
                {item.isPinned ? (
                  <PinOff className="h-3.5 w-3.5" />
                ) : (
                  <Pin className="h-3.5 w-3.5" />
                )}
                {item.isPinned ? t('models:hub.actions.unpin') : t('models:hub.actions.pin')}
              </button>
              <button
                type="button"
                onClick={() => {
                  void handleRevealInExplorer(item.localPath);
                  setOpenRowMenuId(null);
                }}
                className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800"
              >
                <FolderOpen className="h-3.5 w-3.5" />
                {t('models:hub.actions.revealInExplorer')}
              </button>
              <div className="my-1 border-t border-zinc-200 dark:border-zinc-800" />
              <button
                type="button"
                onClick={() => {
                  void handleDeleteLocal(item.id);
                  setOpenRowMenuId(null);
                }}
                className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-rose-600 hover:bg-rose-50 dark:text-rose-400 dark:hover:bg-rose-950/40"
              >
                <Trash2 className="h-3.5 w-3.5" />
                {t('models:hub.actions.delete')}
              </button>
            </div>
          )}
        </div>
      </div>
    );
  };

  return (
    <div className="mx-auto max-w-7xl space-y-6 p-6 md:p-8" data-testid="models-workspace">
      {/* Header */}
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-zinc-900 dark:text-white">
            {t('nav:tabs.models.label')}
          </h1>
          <p className="mt-1 text-sm text-zinc-500 dark:text-zinc-400">{t('models:subtitle')}</p>
        </div>

        {/* Download transport (Auto / HTTP / Xet) + Open Models Folder (Screenshot 2) */}
        <div className="flex items-center gap-2">
          <div
            role="group"
            aria-label={t('models:hub.transportLabel')}
            data-testid="hf-transport-selector"
            className="inline-flex items-center rounded-full border border-zinc-200 bg-zinc-100 p-0.5 dark:border-zinc-800 dark:bg-zinc-900"
          >
            {TRANSPORT_OPTIONS.map((mode) => {
              const active = downloadSettings.transport === mode;
              return (
                <button
                  key={mode}
                  type="button"
                  onClick={() => void handleChangeTransport(mode)}
                  aria-pressed={active}
                  data-testid={`transport-${mode}`}
                  className={`rounded-full px-3 py-1 text-xs font-medium transition-colors ${
                    active
                      ? 'bg-indigo-600 text-white shadow-xs'
                      : 'text-zinc-600 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-100'
                  }`}
                >
                  {t(`models:hub.transports.${mode}`)}
                </button>
              );
            })}
          </div>

          <button
            type="button"
            onClick={() => void handleOpenModelsFolder()}
            title={t('models:hub.openModelsFolder')}
            aria-label={t('models:hub.openModelsFolder')}
            data-testid="open-models-folder-btn"
            className="inline-flex h-8 w-8 items-center justify-center rounded-full border border-zinc-200 bg-white text-zinc-600 hover:bg-zinc-100 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800"
          >
            <FolderOpen className="h-4 w-4" />
          </button>
        </div>
      </div>

      {error && (
        <div
          role="alert"
          className="rounded-xl border border-red-300 bg-red-50 px-4 py-3 text-sm text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300"
        >
          {error}
        </div>
      )}

      {/* 1. Hugging Face Model Hub & On-Device Manager (Always Split View) */}
      <section
        data-testid="model-hub-panel"
        className="overflow-hidden rounded-2xl border border-zinc-200 bg-white shadow-xs dark:border-zinc-800 dark:bg-zinc-950/80"
      >
        {/* Top Toolbar */}
        <div className="flex flex-wrap items-center gap-2.5 border-b border-zinc-200 bg-zinc-50/80 p-3 dark:border-zinc-800 dark:bg-zinc-900/50">
          {/* Discover / On Device Segmented Tabs */}
          <div
            role="tablist"
            className="inline-flex rounded-full border border-zinc-200 bg-white p-0.5 dark:border-zinc-800 dark:bg-zinc-950"
          >
            <button
              type="button"
              role="tab"
              aria-selected={hubTab === 'discover'}
              onClick={() => setHubTab('discover')}
              data-testid="hub-tab-discover"
              className={`rounded-full px-4 py-1.5 text-xs font-semibold transition-colors ${
                hubTab === 'discover'
                  ? 'bg-indigo-600 text-white'
                  : 'text-zinc-600 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-100'
              }`}
            >
              {t('models:hub.discoverTab')}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={hubTab === 'on_device'}
              onClick={() => {
                setHubTab('on_device');
                void refreshSlotsAndConfigs();
              }}
              data-testid="hub-tab-on-device"
              className={`inline-flex items-center gap-1.5 rounded-full px-4 py-1.5 text-xs font-semibold transition-colors ${
                hubTab === 'on_device'
                  ? 'bg-indigo-600 text-white'
                  : 'text-zinc-600 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-100'
              }`}
            >
              {t('models:hub.onDeviceTab')}
              {orderedLocalModels.length > 0 && (
                <span
                  className={`rounded-full px-1.5 py-0.2 text-[10px] ${
                    hubTab === 'on_device'
                      ? 'bg-white/20 text-white'
                      : 'bg-zinc-200 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300'
                  }`}
                >
                  {orderedLocalModels.length}
                </span>
              )}
            </button>
          </div>

          {/* Search Input */}
          <div className="relative min-w-52 flex-1">
            <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-zinc-400" />
            <input
              type="search"
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
              placeholder={t('models:hub.searchPlaceholder')}
              data-testid="hub-search-input"
              className="w-full rounded-full border border-zinc-200 bg-white py-1.5 pl-9 pr-4 text-sm text-zinc-900 placeholder:text-zinc-400 focus:border-indigo-500 focus:outline-none dark:border-zinc-800 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          {/* Filters Button + Popover */}
          <div ref={filtersRef} className="relative">
            <button
              type="button"
              onClick={() => setFiltersOpen((v) => !v)}
              aria-expanded={filtersOpen}
              aria-label={t('models:hub.filtersButton')}
              data-testid="hub-filters-btn"
              className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1.5 text-xs font-medium transition-colors ${
                activeFilterCount > 0 || filtersOpen
                  ? 'border-indigo-500 bg-indigo-500/15 text-indigo-700 dark:text-indigo-300'
                  : 'border-zinc-200 bg-white text-zinc-700 hover:bg-zinc-100 dark:border-zinc-800 dark:bg-zinc-950 dark:text-zinc-300 dark:hover:bg-zinc-800'
              }`}
            >
              <SlidersHorizontal className="h-3.5 w-3.5" />
              {activeFilterCount > 0 && (
                <span className="rounded-full bg-indigo-600 px-1.5 text-[10px] font-semibold text-white">
                  {activeFilterCount}
                </span>
              )}
            </button>
            {filtersOpen && (
              <ModelFiltersPopover
                filters={filters}
                onChange={setFilters}
                onReset={() => setFilters(DEFAULT_MODEL_FILTERS)}
              />
            )}
          </div>

          {/* Dynamic Format Selector (Requirement 3: ONLY backend-supported formats!) */}
          <div ref={formatRef} className="relative">
            <button
              type="button"
              onClick={() => setFormatMenuOpen((v) => !v)}
              aria-expanded={formatMenuOpen}
              data-testid="hub-format-btn"
              className="inline-flex items-center gap-2 rounded-full border border-zinc-200 bg-white px-3.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-800 dark:bg-zinc-950 dark:text-zinc-200 dark:hover:bg-zinc-800"
            >
              {formatFilter === 'recommended' && (
                <Sparkles className="h-3.5 w-3.5 text-indigo-500" />
              )}
              <span>{t(`models:hub.formats.${formatFilter}`)}</span>
              <ChevronDown className="h-3.5 w-3.5 text-zinc-400" />
            </button>
            {formatMenuOpen && (
              <div
                data-testid="hub-format-menu"
                className="absolute right-0 top-10 z-30 w-56 rounded-2xl border border-zinc-200 bg-white p-1.5 shadow-xl dark:border-zinc-700 dark:bg-zinc-900"
              >
                {formatDropdownItems.map((item) => {
                  const selected = formatFilter === item.id;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      onClick={() => {
                        setFormatFilter(item.id);
                        setFormatMenuOpen(false);
                      }}
                      data-testid={`format-option-${item.id}`}
                      className={`flex w-full items-center justify-between gap-2 rounded-xl px-3 py-2 text-xs font-medium transition-colors ${
                        selected
                          ? 'bg-indigo-500/15 text-indigo-700 dark:text-indigo-200'
                          : 'text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800'
                      }`}
                    >
                      <span className="flex items-center gap-2">
                        {item.id === 'recommended' ? (
                          <Sparkles className="h-3.5 w-3.5 text-indigo-400" />
                        ) : item.dotClass ? (
                          <span className={`h-2 w-2 rounded-full ${item.dotClass}`} />
                        ) : (
                          <span className="h-2 w-2" />
                        )}
                        {t(`models:hub.formats.${item.id}`)}
                      </span>
                      {selected && <Check className="h-3.5 w-3.5" />}
                    </button>
                  );
                })}
                <div className="mt-1 border-t border-zinc-200 px-3 py-1.5 text-[10px] text-zinc-500 dark:border-zinc-800 dark:text-zinc-400">
                  {t('models:hub.formats.supportedHint', {
                    os: supportedFormats.os,
                    backend: supportedFormats.recommendedBackend.toUpperCase(),
                  })}
                </div>
              </div>
            )}
          </div>

          {/* Sort Dropdown */}
          <div ref={sortRef} className="relative">
            <button
              type="button"
              onClick={() => setSortMenuOpen((v) => !v)}
              aria-expanded={sortMenuOpen}
              data-testid="hub-sort-btn"
              className="inline-flex items-center gap-1.5 rounded-full border border-zinc-200 bg-white px-3.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-800 dark:bg-zinc-950 dark:text-zinc-200 dark:hover:bg-zinc-800"
            >
              <ArrowDownUp className="h-3.5 w-3.5 text-zinc-400" />
              <span>{t(`models:hub.sort.${sortOption}`)}</span>
              <ChevronDown className="h-3.5 w-3.5 text-zinc-400" />
            </button>
            {sortMenuOpen && (
              <div
                data-testid="hub-sort-menu"
                className="absolute right-0 top-10 z-30 w-52 rounded-2xl border border-zinc-200 bg-white p-1.5 shadow-xl dark:border-zinc-700 dark:bg-zinc-900"
              >
                {SORT_OPTIONS.map((opt) => {
                  const selected = sortOption === opt;
                  return (
                    <button
                      key={opt}
                      type="button"
                      onClick={() => {
                        setSortOption(opt);
                        setSortMenuOpen(false);
                      }}
                      data-testid={`sort-option-${opt}`}
                      className={`flex w-full items-center justify-between rounded-xl px-3 py-2 text-xs font-medium transition-colors ${
                        selected
                          ? 'bg-indigo-500/15 text-indigo-700 dark:text-indigo-200'
                          : 'text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800'
                      }`}
                    >
                      <span>{t(`models:hub.sort.${opt}`)}</span>
                      {selected && <Check className="h-3.5 w-3.5" />}
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        </div>

        {/* Always Split View Body */}
        <div className="grid min-h-[540px] lg:grid-cols-[350px_1fr]">
          {/* Left Pane (Model List) */}
          <div className="flex max-h-[640px] flex-col border-b border-zinc-200 lg:border-b-0 lg:border-r dark:border-zinc-800">
            <div className="flex items-center justify-between gap-2 border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
              <h2 className="text-sm font-semibold text-zinc-900 dark:text-white">
                {hubTab === 'discover'
                  ? t('models:hub.discoverHeading')
                  : t('models:hub.onDeviceHeading')}
              </h2>
              <div className="flex items-center gap-1.5">
                {hubTab === 'on_device' && (
                  <button
                    type="button"
                    onClick={() => setImportOpen((v) => !v)}
                    data-testid="import-local-toggle-btn"
                    className="inline-flex items-center gap-1 rounded-lg border border-zinc-200 bg-zinc-50 px-2 py-1 text-[11px] font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
                  >
                    <Plus className="h-3 w-3" />
                    {t('models:hub.importLocalButton')}
                  </button>
                )}
                <button
                  type="button"
                  onClick={() =>
                    hubTab === 'discover'
                      ? void fetchDiscoverModels()
                      : void refreshSlotsAndConfigs()
                  }
                  aria-label={t('models:hub.refreshList')}
                  className="rounded-lg p-1.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-white"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${discoverLoading ? 'animate-spin' : ''}`} />
                </button>
              </div>
            </div>

            {hubTab === 'on_device' && importOpen && (
              <div className="space-y-2 border-b border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-900/60">
                <input
                  type="text"
                  value={importPath}
                  onChange={(e) => setImportPath(e.target.value)}
                  placeholder={t('models:hub.importPathPlaceholder')}
                  data-testid="import-local-path-input"
                  className="w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
                />
                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => setImportOpen(false)}
                    className="rounded-lg px-2.5 py-1 text-xs text-zinc-500 hover:text-zinc-900 dark:hover:text-zinc-200"
                  >
                    {t('models:hub.importCancel')}
                  </button>
                  <button
                    type="button"
                    disabled={busyAction === 'import' || !importPath.trim()}
                    onClick={() => void handleImportLocalGguf()}
                    data-testid="import-local-confirm-btn"
                    className="rounded-lg bg-indigo-600 px-3 py-1 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
                  >
                    {t('models:hub.importConfirm')}
                  </button>
                </div>
              </div>
            )}

            <div
              role="listbox"
              aria-label={
                hubTab === 'discover'
                  ? t('models:hub.discoverHeading')
                  : t('models:hub.onDeviceHeading')
              }
              className="flex-1 space-y-1 overflow-y-auto p-2.5"
            >
              {hubTab === 'discover' ? (
                discoverLoading && discoverModels.length === 0 ? (
                  <p className="p-4 text-center text-xs text-zinc-500 dark:text-zinc-400">
                    {t('models:hub.loadingModels')}
                  </p>
                ) : discoverModels.length === 0 ? (
                  <p className="p-4 text-center text-xs text-zinc-500 dark:text-zinc-400">
                    {t('models:hub.emptyDiscover')}
                  </p>
                ) : (
                  discoverModels.map((model) => {
                    const accent = getAuthorAccent(model.author);
                    const selected = selectedRepoId === model.id;
                    return (
                      <button
                        key={model.id}
                        ref={(el) => {
                          if (el) {
                            modelItemRefs.current.set(model.id, el);
                          } else {
                            modelItemRefs.current.delete(model.id);
                          }
                        }}
                        type="button"
                        role="option"
                        aria-selected={selected}
                        tabIndex={selected ? 0 : -1}
                        onClick={() => setSelectedRepoId(model.id)}
                        data-testid={`discover-item-${model.repoName}`}
                        className={`flex w-full items-center gap-3 rounded-xl border px-3 py-2.5 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400/80 ${
                          selected
                            ? 'border-indigo-500/50 bg-indigo-500/10 dark:border-indigo-500/40 dark:bg-indigo-500/15'
                            : 'border-transparent hover:bg-zinc-100 dark:hover:bg-zinc-800/70'
                        }`}
                      >
                        <div
                          className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border text-xs font-bold ${accent.bg} ${accent.text}`}
                        >
                          {accent.initials}
                        </div>
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate text-sm font-medium text-zinc-900 dark:text-zinc-100">
                              {model.repoName}
                            </span>
                            <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-sky-400" />
                            {downloads.some(
                              (d) =>
                                d.repoId?.toLowerCase() === model.id.toLowerCase() &&
                                isActiveDownload(d),
                            ) && (
                              <span
                                title={t('models:downloads.status.downloading')}
                                className="h-2 w-2 shrink-0 animate-pulse rounded-full bg-indigo-500"
                              />
                            )}
                            {model.onDevice && (
                              <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-emerald-500" />
                            )}
                          </div>
                          <div className="mt-0.5 flex items-center gap-1 text-[11px] text-zinc-500 dark:text-zinc-400">
                            <span className="truncate">{model.author}</span>
                            {model.verifiedAuthor && (
                              <BadgeCheck className="h-3 w-3 shrink-0 text-emerald-500" />
                            )}
                          </div>
                        </div>
                        <div className="shrink-0 text-right font-mono text-[10px] text-zinc-500 dark:text-zinc-400">
                          <div className="flex items-center justify-end gap-2">
                            <span className="inline-flex items-center gap-0.5">
                              <Heart className="h-2.5 w-2.5" />
                              {formatCompactCount(model.likes)}
                            </span>
                            <span className="inline-flex items-center gap-0.5">
                              <Download className="h-2.5 w-2.5" />
                              {formatCompactCount(model.downloads)}
                            </span>
                          </div>
                          <div className="mt-0.5">{formatRelativeTime(model.lastModified)}</div>
                        </div>
                      </button>
                    );
                  })
                )
              ) : filteredLocalModels.length === 0 ? (
                <p className="p-4 text-center text-xs text-zinc-500 dark:text-zinc-400">
                  {t('models:hub.emptyOnDevice')}
                </p>
              ) : (
                <div className="space-y-4">
                  {pinnedLocals.length > 0 && (
                    <div className="space-y-1">
                      <div className="flex items-center gap-1.5 px-2 text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                        <Pin className="h-3 w-3" />
                        {t('models:hub.pinnedSection')}
                      </div>
                      {pinnedLocals.map(renderLocalModelRow)}
                    </div>
                  )}

                  <div className="space-y-1">
                    <div className="px-2 text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                      {t('models:hub.allModelsSection')}
                    </div>
                    {unpinnedLocals.map(renderLocalModelRow)}
                  </div>
                </div>
              )}
            </div>
          </div>

          {/* Right Pane (Model Detail + Quantizations + Download/Run + README) */}
          <div className="max-h-[640px] overflow-hidden">
            <ModelDetailPane
              detail={detail}
              localMatch={activeLocalForDetail}
              loading={detailLoading}
              selectedQuantId={selectedQuantId}
              downloads={downloads}
              onSelectQuant={setSelectedQuantId}
              onStartDownload={(repoId, quantId) => void handleStartDownload(repoId, quantId)}
              onPauseDownload={(downloadId) => void handlePauseDownload(downloadId)}
              onCancelDownload={(downloadId) => void handleCancelDownload(downloadId)}
              onOpenRunSettings={openRunSettingsForQuant}
              onTogglePin={(id, pinned) => void handleTogglePin(id, pinned)}
              onRevealInExplorer={(path) => void handleRevealInExplorer(path)}
              onDeleteLocal={(id) => void handleDeleteLocal(id)}
            />
          </div>
        </div>
      </section>

      {/* 2. Active Model Downloads Panel (visible ONLY while any model is actively downloading/paused) */}
      <ModelDownloadsPanel
        downloads={downloads}
        onSelectModel={(repoId, quantId) => handleJumpToModel(repoId, quantId, false)}
        onPauseDownload={(downloadId) => void handlePauseDownload(downloadId)}
        onResumeDownload={(repoId, quantId) => void handleStartDownload(repoId, quantId)}
        onCancelDownload={(downloadId) => void handleCancelDownload(downloadId)}
      />

      {/* 3. Active llama-server Slots & Live Telemetry (Below Model Hub & Downloads) */}
      <section
        data-testid="llama-slots-panel"
        className="space-y-4 rounded-2xl border border-zinc-200 bg-white p-5 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70"
      >
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <h2 className="flex items-center gap-2 text-base font-semibold text-zinc-900 dark:text-white">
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
              onClick={() => void refreshSlotsAndConfigs()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-3 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
            >
              <RefreshCw className="h-3.5 w-3.5" />
              {t('models:slots.refreshButton')}
            </button>
            <button
              type="button"
              disabled={runningCount === 0 || busyAction === 'stop-all'}
              onClick={() => void handleStopAll()}
              data-testid="stop-all-slots-btn"
              className="inline-flex items-center gap-1.5 rounded-lg border border-red-300 bg-red-50 px-3 py-1.5 text-xs font-medium text-red-700 hover:bg-red-100 disabled:opacity-50 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300 dark:hover:bg-red-950/60"
            >
              <Square className="h-3.5 w-3.5" />
              {t('models:slots.stopAllButton')}
            </button>
          </div>
        </div>

        {configs.length === 0 ? (
          <p className="text-xs text-zinc-500 dark:text-zinc-400">{t('models:slots.emptySlots')}</p>
        ) : (
          <div className="space-y-3">
            {configs.map((cfg) => {
              const slot = slots.find((s) => s.configId === cfg.id);
              const state = slot?.state ?? 'stopped';
              const isRunning = state === 'running' || state === 'starting';
              const logsOpen = Boolean(expandedLogs[cfg.id]);
              const logs = slot?.recentLogs ?? [];
              const stateBadgeClass =
                state === 'running'
                  ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300'
                  : state === 'error'
                    ? 'border-red-500/40 bg-red-500/10 text-red-700 dark:text-red-300'
                    : 'border-zinc-300 bg-zinc-100 text-zinc-700 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300';

              return (
                <div
                  key={cfg.id}
                  data-testid={`llama-slot-card-${cfg.id}`}
                  className="space-y-3 rounded-xl border border-zinc-200 bg-zinc-50 p-4 dark:border-zinc-800 dark:bg-zinc-900/40"
                >
                  <div className="flex flex-wrap items-start justify-between gap-3">
                    <div className="space-y-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-sm font-semibold text-zinc-900 dark:text-white">
                          {cfg.name}
                        </span>
                        {(cfg.assignedModules.length > 0
                          ? cfg.assignedModules
                          : (['chats'] as const)
                        ).map((mod) => (
                          <span
                            key={mod}
                            className="rounded-full border border-indigo-500/30 bg-indigo-500/10 px-2 py-0.5 text-[11px] font-medium text-indigo-700 dark:text-indigo-300"
                          >
                            {t(`models:runSettings.modules.${mod}`)}
                          </span>
                        ))}
                        <span
                          className={`rounded-full border px-2 py-0.5 text-[11px] font-medium ${stateBadgeClass}`}
                        >
                          {t(`models:slots.states.${state}`)}
                        </span>
                      </div>
                      <div className="break-all font-mono text-[11px] text-zinc-500 dark:text-zinc-400">
                        {cfg.modelPath}
                      </div>
                    </div>

                    <div className="flex flex-wrap items-center gap-1.5">
                      {isRunning ? (
                        <button
                          type="button"
                          disabled={busyAction === `stop:${cfg.id}`}
                          onClick={() => void handleStopSlot(cfg.id)}
                          data-testid={`stop-slot-${cfg.id}`}
                          className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/10 px-2.5 py-1 text-xs font-medium text-amber-700 hover:bg-amber-500/20 disabled:opacity-50 dark:text-amber-300"
                        >
                          <Square className="h-3 w-3" />
                          {t('models:slots.stopButton')}
                        </button>
                      ) : (
                        <button
                          type="button"
                          disabled={busyAction === `start:${cfg.id}`}
                          onClick={() => void handleStartSlot(cfg.id)}
                          data-testid={`start-slot-${cfg.id}`}
                          className="inline-flex items-center gap-1 rounded-lg bg-emerald-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                        >
                          <Play className="h-3 w-3" />
                          {t('models:slots.startButton')}
                        </button>
                      )}
                      {cfg.targetTab !== 'models' && onNavigateTab && (
                        <button
                          type="button"
                          onClick={() => onNavigateTab(cfg.targetTab)}
                          className="inline-flex items-center gap-1 rounded-lg border border-indigo-500/40 bg-indigo-500/10 px-2.5 py-1 text-xs font-medium text-indigo-700 hover:bg-indigo-500/20 dark:text-indigo-300"
                        >
                          <ExternalLink className="h-3 w-3" />
                          {t('models:slots.openWorkspaceButton')}
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={() => openRunSettingsForExistingConfig(cfg)}
                        className="rounded-lg border border-zinc-300 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
                      >
                        {t('models:slots.editButton')}
                      </button>
                      <button
                        type="button"
                        disabled={busyAction === `delete:${cfg.id}`}
                        onClick={() => void handleDeleteConfig(cfg.id)}
                        className="inline-flex items-center gap-1 rounded-lg border border-red-300 bg-red-50 px-2 py-1 text-xs text-red-700 hover:bg-red-100 disabled:opacity-50 dark:border-red-900/60 dark:bg-red-950/30 dark:text-red-300"
                      >
                        <Trash2 className="h-3 w-3" />
                        {t('models:slots.deleteButton')}
                      </button>
                    </div>
                  </div>

                  {/* Live Telemetry Strip */}
                  <div className="grid gap-2 text-xs sm:grid-cols-2 lg:grid-cols-4">
                    <div className="rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 font-mono text-zinc-700 dark:border-zinc-800 dark:bg-zinc-950/70 dark:text-zinc-300">
                      {slot?.metrics.predictedTokensPerSec != null
                        ? t('models:slots.genTps', {
                            tps: slot.metrics.predictedTokensPerSec.toFixed(1),
                          })
                        : t('models:slots.tpsPending')}
                    </div>
                    <div className="rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 font-mono text-zinc-700 dark:border-zinc-800 dark:bg-zinc-950/70 dark:text-zinc-300">
                      {slot?.metrics.promptTokensPerSec != null
                        ? t('models:slots.promptTps', {
                            tps: slot.metrics.promptTokensPerSec.toFixed(1),
                          })
                        : t('models:slots.tpsPending')}
                    </div>
                    <div className="rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 font-mono text-zinc-700 dark:border-zinc-800 dark:bg-zinc-950/70 dark:text-zinc-300">
                      {t('models:slots.kvCacheLabel', {
                        percent: (slot?.metrics.kvCacheUsagePercent ?? 0).toFixed(1),
                        used: slot?.metrics.kvCacheUsedTokens ?? 0,
                        total: slot?.metrics.kvCacheTotalTokens ?? cfg.ctxSize,
                      })}
                    </div>
                    <div className="rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 font-mono text-zinc-700 dark:border-zinc-800 dark:bg-zinc-950/70 dark:text-zinc-300">
                      {slot?.metrics.vramUsedMb != null && slot.metrics.vramTotalMb != null
                        ? t('models:slots.vramLabel', {
                            used: slot.metrics.vramUsedMb,
                            total: slot.metrics.vramTotalMb,
                          })
                        : `${cfg.ctxSize} ctx · NGL ${cfg.nGpuLayers}`}
                    </div>
                  </div>

                  {slot?.endpointUrl && (
                    <div className="flex flex-wrap items-center gap-4 font-mono text-[11px] text-zinc-500 dark:text-zinc-400">
                      <span>{t('models:slots.endpointLabel', { url: slot.endpointUrl })}</span>
                      {slot.pid != null && (
                        <span>{t('models:slots.pidLabel', { pid: slot.pid })}</span>
                      )}
                    </div>
                  )}

                  {slot?.lastError && (
                    <div className="rounded-lg border border-red-300 bg-red-50 px-2.5 py-1.5 text-xs text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300">
                      {slot.lastError}
                    </div>
                  )}

                  {/* Collapsible Server Log Viewer */}
                  <div>
                    <button
                      type="button"
                      onClick={() =>
                        setExpandedLogs((prev) => ({ ...prev, [cfg.id]: !prev[cfg.id] }))
                      }
                      className="inline-flex items-center gap-1.5 text-xs font-medium text-zinc-600 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-200"
                    >
                      <Terminal className="h-3.5 w-3.5" />
                      {t('models:slots.logsToggle', { count: logs.length })}
                      {logsOpen ? (
                        <ChevronUp className="h-3.5 w-3.5" />
                      ) : (
                        <ChevronDown className="h-3.5 w-3.5" />
                      )}
                    </button>
                    {logsOpen && (
                      <pre
                        data-testid={`slot-logs-${cfg.id}`}
                        className="mt-2 max-h-48 overflow-auto rounded-lg border border-zinc-200 bg-zinc-950 p-3 font-mono text-[11px] text-zinc-200 dark:border-zinc-800"
                      >
                        {logs.length > 0 ? logs.join('\n') : t('models:slots.emptyLogs')}
                      </pre>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Run Settings Modal (Basic + Advanced grouped + Live VRAM + Auto-Navigate) */}
      <ModelRunSettingsModal
        target={runTarget}
        busy={busyAction === 'load-model' || busyAction === 'save-run'}
        onClose={() => setRunTarget(null)}
        onSaveOnly={handleSaveRunSettings}
        onLoadModel={handleLoadModelAndNavigate}
      />
    </div>
  );
}

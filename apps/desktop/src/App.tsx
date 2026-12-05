import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Languages, Moon, PanelLeftClose, RotateCcw, Sun } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  AppSettingsSchema,
  HardwareTelemetrySchema,
  HfDownloadProgressSchema,
  LanguagePreferencesSchema,
  SidebarLayoutSchema,
  type AppSettings,
  type EngineHealth,
  type HardwareTelemetry,
  type HfDownloadProgress,
  type LanguagePreferences,
  type SidecarStatus,
  type SidebarLayout,
  type ThemeMode,
} from '@myagent/shared';
import { setUiLanguage } from './i18n';
import {
  createDefaultSidebarLayout,
  navRegistry,
  reorderSidebarLayout,
  toggleTabVisibility,
  type NavTabDefinition,
} from './navigation/NavRegistry';
import { CommandPalette, type CommandPaletteItem } from './components/layout/CommandPalette';
import { Sidebar } from './components/layout/Sidebar';
import { WorkspacePlaceholder } from './components/layout/WorkspacePlaceholder';
import { ChatsWorkspace } from './components/chats/ChatsWorkspace';
import {
  DownloadToastContainer,
  type DownloadToastItem,
} from './components/models/DownloadToastContainer';
import { extractRepoName } from './components/models/ModelDownloadsPanel';
import { ModelsWorkspace, type FocusModelRequest } from './components/models/ModelsWorkspace';
import { AppearanceSettingsCard } from './components/settings/AppearanceSettingsCard';
import { CommandGuardCard } from './components/settings/CommandGuardCard';
import { CredentialVaultCard } from './components/settings/CredentialVaultCard';
import { FolderPoliciesCard } from './components/settings/FolderPoliciesCard';
import { HardwareSettingsCard } from './components/settings/HardwareSettingsCard';
import { HuggingFaceSettingsCard } from './components/settings/HuggingFaceSettingsCard';
import { LanguageSettingsCard } from './components/settings/LanguageSettingsCard';
import { LlamaBinaryManagerCard } from './components/settings/LlamaBinaryManagerCard';
import { SandboxManagerCard } from './components/settings/SandboxManagerCard';
import { SecurityAuditCard } from './components/settings/SecurityAuditCard';
import { SidebarPreferencesCard } from './components/settings/SidebarPreferencesCard';

interface BootstrapInfo {
  dataDir: string;
  dbPath: string;
  sidecar: SidecarStatus;
}

interface ErrorState {
  key: 'bootstrapFailed' | 'preferencesSaveFailed' | 'settingsSaveFailed';
  message: string;
}

type SettingsSection = 'general' | 'hardware' | 'security' | 'diagnostics';

const DEFAULT_PREFERENCES: LanguagePreferences = {
  uiLanguage: 'pl',
  aiLanguage: 'auto',
};

const DEFAULT_APP_SETTINGS: AppSettings = {
  theme: 'dark',
  computeBackend: 'auto',
  vramLimitGb: null,
};

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function applyTheme(theme: ThemeMode): void {
  if (typeof document === 'undefined') {
    return;
  }
  document.documentElement.classList.toggle('dark', theme === 'dark');
}

export function App() {
  const { t } = useTranslation(['common', 'errors', 'nav', 'settings']);
  const [info, setInfo] = useState<BootstrapInfo | null>(null);
  const [health, setHealth] = useState<EngineHealth | null>(null);
  const [telemetry, setTelemetry] = useState<HardwareTelemetry | null>(null);
  const [preferences, setPreferences] = useState<LanguagePreferences>(DEFAULT_PREFERENCES);
  const preferencesRef = useRef<LanguagePreferences>(DEFAULT_PREFERENCES);
  const preferencesQueueRef = useRef<Promise<void>>(Promise.resolve());
  const pendingPreferencesWritesRef = useRef(0);
  const [preferencesSaving, setPreferencesSaving] = useState(false);

  const [appSettings, setAppSettings] = useState<AppSettings>(DEFAULT_APP_SETTINGS);
  const appSettingsRef = useRef<AppSettings>(DEFAULT_APP_SETTINGS);
  const settingsQueueRef = useRef<Promise<void>>(Promise.resolve());
  const pendingSettingsWritesRef = useRef(0);
  const [settingsSaving, setSettingsSaving] = useState(false);

  const [sidebarLayout, setSidebarLayout] = useState<SidebarLayout>(() =>
    createDefaultSidebarLayout(),
  );
  const sidebarLayoutRef = useRef<SidebarLayout>(sidebarLayout);
  const layoutQueueRef = useRef<Promise<void>>(Promise.resolve());
  const pendingLayoutWritesRef = useRef(0);
  const [layoutSaving, setLayoutSaving] = useState(false);

  const [activeTabId, setActiveTabId] = useState<string>('settings');
  const [settingsSection, setSettingsSection] = useState<SettingsSection>('general');
  const [auditRefreshSignal, setAuditRefreshSignal] = useState(0);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [registryVersion, setRegistryVersion] = useState(0);
  const [hydrated, setHydrated] = useState(() => !isTauriRuntime());
  const [errorState, setErrorState] = useState<ErrorState | null>(null);

  // Global Hugging Face multi-model downloads & completion toast notifications
  const [hfDownloads, setHfDownloads] = useState<HfDownloadProgress[]>([]);
  const [downloadToasts, setDownloadToasts] = useState<DownloadToastItem[]>([]);
  const [completedDownloadSeq, setCompletedDownloadSeq] = useState(0);
  const [focusModelRequest, setFocusModelRequest] = useState<FocusModelRequest | null>(null);
  const notifiedDownloadKeysRef = useRef<Set<string>>(new Set());
  const toastTimersRef = useRef<Map<string, number>>(new Map());

  const dismissDownloadToast = useCallback((toastId: string) => {
    const timer = toastTimersRef.current.get(toastId);
    if (timer !== undefined) {
      window.clearTimeout(timer);
      toastTimersRef.current.delete(toastId);
    }
    setDownloadToasts((current) => current.filter((item) => item.id !== toastId));
  }, []);

  const pushDownloadToast = useCallback((item: DownloadToastItem) => {
    setDownloadToasts((current) => [
      ...current.filter((existing) => existing.id !== item.id),
      item,
    ]);
    const timeoutMs = item.kind === 'completed' ? 10000 : 12000;
    const timerId = window.setTimeout(() => {
      toastTimersRef.current.delete(item.id);
      setDownloadToasts((current) => current.filter((existing) => existing.id !== item.id));
    }, timeoutMs);
    toastTimersRef.current.set(item.id, timerId);
  }, []);

  const reconcileDownloadNotifications = useCallback(
    (nextList: HfDownloadProgress[], suppressToasts = false) => {
      let newlyCompleted = false;
      for (const dl of nextList) {
        if (dl.status !== 'completed' && dl.status !== 'error') {
          continue;
        }
        const key = `${dl.downloadId ?? `${dl.repoId ?? ''}:${dl.quantId ?? ''}`}:${dl.status}`;
        if (notifiedDownloadKeysRef.current.has(key)) {
          continue;
        }
        notifiedDownloadKeysRef.current.add(key);
        if (dl.status === 'completed') {
          newlyCompleted = true;
        }
        if (!suppressToasts) {
          pushDownloadToast({
            id: key,
            kind: dl.status === 'completed' ? 'completed' : 'error',
            repoId: dl.repoId ?? '',
            repoName: extractRepoName(dl.repoId) || dl.filename || '',
            quantId: dl.quantId,
            errorMessage: dl.error,
          });
        }
      }
      if (newlyCompleted && !suppressToasts) {
        setCompletedDownloadSeq((seq) => seq + 1);
      }
    },
    [pushDownloadToast],
  );

  useEffect(() => {
    const timers = toastTimersRef.current;
    return () => {
      for (const timer of timers.values()) {
        window.clearTimeout(timer);
      }
      timers.clear();
    };
  }, []);

  useEffect(() => navRegistry.subscribe(() => setRegistryVersion((v) => v + 1)), []);

  // Global Ctrl+K / Cmd+K shortcut for Command Palette
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setPaletteOpen((open) => !open);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  // Initial one-time hydration
  useEffect(() => {
    let active = true;
    const load = async () => {
      if (!isTauriRuntime()) {
        applyTheme(DEFAULT_APP_SETTINGS.theme);
        return;
      }
      try {
        const [bootstrap, storedPrefs, storedLayout, storedSettings, initialTelemetry] =
          await Promise.all([
            invoke<BootstrapInfo>('get_bootstrap_info'),
            invoke<LanguagePreferences>('get_language_preferences'),
            invoke<SidebarLayout>('get_sidebar_layout'),
            invoke<AppSettings>('get_app_settings'),
            invoke<HardwareTelemetry>('get_hardware_telemetry'),
          ]);
        if (!active) return;

        setInfo(bootstrap);
        const parsedPrefs = LanguagePreferencesSchema.parse(storedPrefs);
        preferencesRef.current = parsedPrefs;
        setPreferences(parsedPrefs);
        await setUiLanguage(parsedPrefs.uiLanguage);

        const parsedLayout = SidebarLayoutSchema.parse(storedLayout);
        sidebarLayoutRef.current = parsedLayout;
        setSidebarLayout(parsedLayout);

        const parsedSettings = AppSettingsSchema.parse(storedSettings);
        appSettingsRef.current = parsedSettings;
        setAppSettings(parsedSettings);
        applyTheme(parsedSettings.theme);

        setTelemetry(HardwareTelemetrySchema.parse(initialTelemetry));

        const engineHealth = await invoke<EngineHealth>('ping_engine');
        if (!active) return;
        setHealth(engineHealth);
      } catch (err) {
        if (!active) return;
        const message = err instanceof Error ? err.message : String(err);
        setErrorState({ key: 'bootstrapFailed', message });
      } finally {
        if (active) {
          setHydrated(true);
        }
      }
    };
    void load();
    return () => {
      active = false;
    };
  }, []);

  // Poll non-blocking hardware telemetry snapshot from Rust background monitor
  useEffect(() => {
    if (!isTauriRuntime()) {
      return;
    }
    let active = true;
    const intervalId = window.setInterval(async () => {
      try {
        const snapshot = await invoke<HardwareTelemetry>('get_hardware_telemetry');
        if (!active) return;
        setTelemetry(HardwareTelemetrySchema.parse(snapshot));
      } catch {
        // Non-fatal: keep last known telemetry reading.
      }
    }, 2500);

    return () => {
      active = false;
      window.clearInterval(intervalId);
    };
  }, []);

  // Hydrate any in-progress HF downloads once on startup (without re-toasting old finished ones)
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    const loadDownloads = async () => {
      try {
        const raw = await invoke<HfDownloadProgress[]>('list_hf_downloads');
        if (!active) return;
        const parsed = raw.map((item) => HfDownloadProgressSchema.parse(item));
        reconcileDownloadNotifications(parsed, true);
        setHfDownloads(parsed);
      } catch {
        // Non-fatal
      }
    };
    void loadDownloads();
    return () => {
      active = false;
    };
  }, [reconcileDownloadNotifications]);

  // Poll active HF downloads globally so completion toasts appear across all tabs
  const hasTransferringDownload = hfDownloads.some(
    (d) => d.status === 'downloading' || d.status === 'verifying',
  );
  useEffect(() => {
    if (!isTauriRuntime() || !hasTransferringDownload) return;
    let active = true;
    const poll = window.setInterval(async () => {
      try {
        const raw = await invoke<HfDownloadProgress[]>('list_hf_downloads');
        if (!active) return;
        const parsed = raw.map((item) => HfDownloadProgressSchema.parse(item));
        setHfDownloads(parsed);
        reconcileDownloadNotifications(parsed, false);
      } catch {
        // Non-fatal
      }
    }, 450);
    return () => {
      active = false;
      window.clearInterval(poll);
    };
  }, [hasTransferringDownload, reconcileDownloadNotifications]);

  const syncHfDownloads = useCallback(async () => {
    if (!isTauriRuntime()) return;
    const raw = await invoke<HfDownloadProgress[]>('list_hf_downloads');
    const parsed = raw.map((item) => HfDownloadProgressSchema.parse(item));
    setHfDownloads(parsed);
    reconcileDownloadNotifications(parsed, false);
  }, [reconcileDownloadNotifications]);

  const handleStartHfDownload = useCallback(
    async (repoId: string, quantId: string): Promise<HfDownloadProgress | null> => {
      if (!isTauriRuntime()) return null;
      const started = HfDownloadProgressSchema.parse(
        await invoke<HfDownloadProgress>('start_hf_download', { repoId, quantId }),
      );
      await syncHfDownloads();
      return started;
    },
    [syncHfDownloads],
  );

  const handlePauseHfDownload = useCallback(
    async (downloadId: string | null): Promise<void> => {
      if (!isTauriRuntime()) return;
      await invoke<HfDownloadProgress>('pause_hf_download', { downloadId });
      await syncHfDownloads();
    },
    [syncHfDownloads],
  );

  const handleCancelHfDownload = useCallback(
    async (downloadId: string | null): Promise<void> => {
      if (!isTauriRuntime()) return;
      await invoke<HfDownloadProgress>('cancel_hf_download', { downloadId });
      await syncHfDownloads();
    },
    [syncHfDownloads],
  );

  const handleOpenModelFromToast = useCallback((repoId: string, quantId: string | null) => {
    setActiveTabId('models');
    setFocusModelRequest({
      repoId,
      quantId,
      preferOnDevice: true,
      nonce: Date.now(),
    });
  }, []);

  void registryVersion;
  const allTabs = navRegistry.resolveAllTabs(sidebarLayout);
  const visibleTabs = navRegistry.resolveVisibleTabs(sidebarLayout);
  const activeTab =
    visibleTabs.find((tab) => tab.id === activeTabId) ??
    visibleTabs[0] ??
    navRegistry.getTab('settings');

  const mutateSidebarLayout = (
    updater: (current: SidebarLayout) => SidebarLayout,
  ): Promise<void> => {
    pendingLayoutWritesRef.current += 1;
    setLayoutSaving(true);

    const run = layoutQueueRef.current.then(async () => {
      setErrorState(null);
      try {
        const next = updater(sidebarLayoutRef.current);
        if (isTauriRuntime()) {
          try {
            await invoke<SidebarLayout>('set_sidebar_layout', { layout: next });
          } catch (err) {
            const message = err instanceof Error ? err.message : String(err);
            setErrorState({ key: 'preferencesSaveFailed', message });
            throw err;
          }
        }
        sidebarLayoutRef.current = next;
        setSidebarLayout(next);
      } finally {
        pendingLayoutWritesRef.current = Math.max(0, pendingLayoutWritesRef.current - 1);
        setLayoutSaving(pendingLayoutWritesRef.current > 0);
      }
    });

    layoutQueueRef.current = run.catch(() => {});
    return run;
  };

  const mutateAppSettings = (updater: (current: AppSettings) => AppSettings): Promise<void> => {
    pendingSettingsWritesRef.current += 1;
    setSettingsSaving(true);

    const run = settingsQueueRef.current.then(async () => {
      setErrorState(null);
      try {
        const next = updater(appSettingsRef.current);
        if (isTauriRuntime()) {
          try {
            await invoke<AppSettings>('set_app_settings', { settings: next });
          } catch (err) {
            const message = err instanceof Error ? err.message : String(err);
            setErrorState({ key: 'settingsSaveFailed', message });
            throw err;
          }
        }
        appSettingsRef.current = next;
        setAppSettings(next);
        applyTheme(next.theme);
      } finally {
        pendingSettingsWritesRef.current = Math.max(0, pendingSettingsWritesRef.current - 1);
        setSettingsSaving(pendingSettingsWritesRef.current > 0);
      }
    });

    settingsQueueRef.current = run.catch(() => {});
    return run;
  };

  const mutateLanguagePreferences = (
    updater: (current: LanguagePreferences) => LanguagePreferences,
  ): Promise<void> => {
    pendingPreferencesWritesRef.current += 1;
    setPreferencesSaving(true);

    const run = preferencesQueueRef.current.then(async () => {
      setErrorState(null);
      try {
        const next = updater(preferencesRef.current);
        if (isTauriRuntime()) {
          try {
            await invoke<LanguagePreferences>('set_language_preferences', { preferences: next });
          } catch (err) {
            const message = err instanceof Error ? err.message : String(err);
            setErrorState({ key: 'preferencesSaveFailed', message });
            throw err;
          }
        }
        preferencesRef.current = next;
        setPreferences(next);
        await setUiLanguage(next.uiLanguage);
      } finally {
        pendingPreferencesWritesRef.current = Math.max(0, pendingPreferencesWritesRef.current - 1);
        setPreferencesSaving(pendingPreferencesWritesRef.current > 0);
      }
    });

    preferencesQueueRef.current = run.catch(() => {});
    return run;
  };

  const handleUpdatePreferences = async (patch: Partial<LanguagePreferences>) => {
    if (!hydrated) {
      return;
    }
    await mutateLanguagePreferences((current) => ({ ...current, ...patch }));
  };

  const handleToggleCollapse = () => {
    if (!hydrated || layoutSaving) {
      return;
    }
    void mutateSidebarLayout((current) => ({
      ...current,
      collapsed: !current.collapsed,
    })).catch(() => {});
  };

  const handleToggleVisibility = async (tab: NavTabDefinition) => {
    if (!hydrated) {
      return;
    }
    await mutateSidebarLayout((current) => toggleTabVisibility(current, tab));
  };

  const handleResetLayout = async () => {
    if (!hydrated) {
      return;
    }
    await mutateSidebarLayout(() => createDefaultSidebarLayout());
  };

  const handleReorderTabs = (activeId: string, overId: string) => {
    if (!hydrated || layoutSaving) {
      return;
    }
    void mutateSidebarLayout((current) =>
      reorderSidebarLayout(navRegistry, current, activeId, overId),
    ).catch(() => {});
  };

  const handleChangeTheme = async (theme: ThemeMode) => {
    if (!hydrated) {
      return;
    }
    await mutateAppSettings((current) => ({ ...current, theme }));
  };

  const handleUpdateHardwareSettings = async (next: AppSettings) => {
    if (!hydrated) {
      return;
    }
    await mutateAppSettings((current) => ({
      ...current,
      computeBackend: next.computeBackend,
      vramLimitGb: next.vramLimitGb,
    }));
  };

  const commandItems = useMemo<CommandPaletteItem[]>(() => {
    const navCommands: CommandPaletteItem[] = visibleTabs.map((tab) => {
      const label = tab.labelKey ? t(`nav:${tab.labelKey}`) : (tab.customLabel ?? tab.id);
      return {
        id: `nav:${tab.id}`,
        label,
        keywords: tab.id,
        group: 'navigation',
        icon: tab.icon,
        onSelect: () => setActiveTabId(tab.id),
      };
    });

    const nextTheme: ThemeMode = appSettings.theme === 'dark' ? 'light' : 'dark';
    const nextLang = preferences.uiLanguage === 'pl' ? 'en' : 'pl';

    const actionCommands: CommandPaletteItem[] = [
      {
        id: 'action:toggle-theme',
        label:
          nextTheme === 'light'
            ? t('common:commandPalette.actions.switchToLight')
            : t('common:commandPalette.actions.switchToDark'),
        keywords: 'theme dark light motyw',
        group: 'actions',
        icon: nextTheme === 'light' ? Sun : Moon,
        disabled: !hydrated || settingsSaving,
        onSelect: () => {
          void handleChangeTheme(nextTheme).catch(() => {});
        },
      },
      {
        id: 'action:toggle-language',
        label:
          nextLang === 'en'
            ? t('common:commandPalette.actions.switchToEn')
            : t('common:commandPalette.actions.switchToPl'),
        keywords: 'language pl en polish english jezyk',
        group: 'actions',
        icon: Languages,
        disabled: !hydrated || preferencesSaving,
        onSelect: () => {
          void handleUpdatePreferences({ uiLanguage: nextLang }).catch(() => {});
        },
      },
      {
        id: 'action:toggle-sidebar',
        label: t('common:commandPalette.actions.toggleSidebar'),
        keywords: 'sidebar collapse expand menu',
        group: 'actions',
        icon: PanelLeftClose,
        disabled: !hydrated || layoutSaving,
        onSelect: handleToggleCollapse,
      },
      {
        id: 'action:reset-sidebar',
        label: t('common:commandPalette.actions.resetSidebar'),
        keywords: 'reset sidebar layout menu',
        group: 'actions',
        icon: RotateCcw,
        disabled: !hydrated || layoutSaving,
        onSelect: () => {
          void handleResetLayout().catch(() => {});
        },
      },
    ];

    return [...navCommands, ...actionCommands];
  }, [
    visibleTabs,
    appSettings.theme,
    preferences.uiLanguage,
    hydrated,
    settingsSaving,
    preferencesSaving,
    layoutSaving,
    t,
  ]);

  const restartsLabel = info
    ? t('common:plurals.restarts', { count: info.sidecar.restartCount })
    : '';

  const engineStatusLabel = health
    ? health.status === 'ok'
      ? t('common:status.healthy')
      : t('common:status.degraded')
    : '';

  const engineStatusClass =
    health?.status === 'degraded'
      ? 'mt-1 font-mono text-amber-600 dark:text-amber-400'
      : 'mt-1 font-mono text-emerald-600 dark:text-emerald-400';

  const settingsSections: readonly SettingsSection[] = [
    'general',
    'hardware',
    'security',
    'diagnostics',
  ];

  return (
    <div className="flex h-screen overflow-hidden bg-zinc-50 text-zinc-900 dark:bg-zinc-950 dark:text-zinc-100">
      <Sidebar
        tabs={visibleTabs}
        activeTabId={activeTab?.id ?? 'settings'}
        collapsed={sidebarLayout.collapsed}
        collapseDisabled={!hydrated || layoutSaving}
        reorderDisabled={!hydrated || layoutSaving}
        telemetry={telemetry}
        onSelectTab={setActiveTabId}
        onToggleCollapse={handleToggleCollapse}
        onReorderTabs={handleReorderTabs}
        onOpenCommandPalette={() => setPaletteOpen(true)}
      />

      <main className="flex-1 overflow-y-auto">
        {activeTab?.id === 'settings' ? (
          <div className="mx-auto max-w-3xl space-y-5 p-8">
            <div className="flex items-start justify-between gap-4">
              <div>
                <h1 className="text-2xl font-semibold tracking-tight text-zinc-900 dark:text-white">
                  {t('nav:tabs.settings.label')}
                </h1>
                <p className="mt-1 text-sm text-zinc-500 dark:text-zinc-400">
                  {t('common:subtitle')}
                </p>
              </div>
              <span className="shrink-0 rounded-full border border-zinc-300 bg-zinc-100 px-3 py-1 text-xs font-medium text-zinc-700 dark:border-zinc-700 dark:bg-zinc-800/80 dark:text-zinc-300">
                {t('common:phaseBadge')}
              </span>
            </div>

            {errorState && (
              <div className="rounded-lg border border-red-300 bg-red-50 p-3 text-sm text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300">
                {t(`errors:${errorState.key}`, { message: errorState.message })}
              </div>
            )}

            {/* Settings Section Tabs */}
            <div
              role="tablist"
              aria-label={t('nav:tabs.settings.label')}
              className="flex flex-wrap gap-2 border-b border-zinc-200 pb-3 dark:border-zinc-800"
            >
              {settingsSections.map((section) => {
                const isSelected = settingsSection === section;
                return (
                  <button
                    key={section}
                    type="button"
                    role="tab"
                    aria-selected={isSelected}
                    onClick={() => setSettingsSection(section)}
                    className={`rounded-lg px-3.5 py-1.5 text-sm font-medium transition-colors ${
                      isSelected
                        ? 'bg-indigo-600 text-white'
                        : 'bg-zinc-200/70 text-zinc-700 hover:bg-zinc-200 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800'
                    }`}
                  >
                    {t(`settings:sections.${section}`)}
                  </button>
                );
              })}
            </div>

            {settingsSection === 'general' && (
              <div className="space-y-5">
                <AppearanceSettingsCard
                  theme={appSettings.theme}
                  disabled={!hydrated || settingsSaving}
                  onChangeTheme={handleChangeTheme}
                />

                <LanguageSettingsCard
                  preferences={preferences}
                  disabled={!hydrated || preferencesSaving}
                  onUpdate={handleUpdatePreferences}
                />

                <SidebarPreferencesCard
                  tabs={allTabs}
                  layout={sidebarLayout}
                  disabled={!hydrated || layoutSaving}
                  onToggleVisibility={handleToggleVisibility}
                  onResetLayout={handleResetLayout}
                />
              </div>
            )}

            {settingsSection === 'hardware' && (
              <div className="space-y-5">
                <HardwareSettingsCard
                  settings={appSettings}
                  telemetry={telemetry}
                  disabled={!hydrated || settingsSaving}
                  onUpdate={handleUpdateHardwareSettings}
                />
                <LlamaBinaryManagerCard
                  onBinaryMutated={() => setAuditRefreshSignal((v) => v + 1)}
                />
                <HuggingFaceSettingsCard
                  onTokenMutated={() => setAuditRefreshSignal((v) => v + 1)}
                />
              </div>
            )}

            {settingsSection === 'security' && (
              <div className="space-y-5">
                <CredentialVaultCard onVaultMutated={() => setAuditRefreshSignal((v) => v + 1)} />
                <FolderPoliciesCard onPolicyMutated={() => setAuditRefreshSignal((v) => v + 1)} />
                <CommandGuardCard onGuardMutated={() => setAuditRefreshSignal((v) => v + 1)} />
                <SandboxManagerCard onSandboxMutated={() => setAuditRefreshSignal((v) => v + 1)} />
                <SecurityAuditCard refreshSignal={auditRefreshSignal} />
              </div>
            )}

            {settingsSection === 'diagnostics' && (
              <section className="space-y-4 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
                <div>
                  <h2 className="text-base font-medium text-zinc-900 dark:text-white">
                    {t('settings:diagnostics.sectionTitle')}
                  </h2>
                  <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
                    {t('settings:diagnostics.sectionDescription')}
                  </p>
                </div>

                <div className="grid gap-3 text-sm">
                  <div className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-900/50">
                    <div className="text-xs uppercase tracking-wider text-zinc-500">
                      {t('common:diagnostics.dataDirectory')}
                    </div>
                    <div className="mt-1 font-mono text-zinc-800 dark:text-zinc-200">
                      {info?.dataDir ?? t('common:status.loading')}
                    </div>
                  </div>
                  <div className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-900/50">
                    <div className="text-xs uppercase tracking-wider text-zinc-500">
                      {t('common:diagnostics.sqliteDatabase')}
                    </div>
                    <div className="mt-1 font-mono text-zinc-800 dark:text-zinc-200">
                      {info?.dbPath ?? t('common:status.loading')}
                    </div>
                  </div>
                  <div className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-900/50">
                    <div className="text-xs uppercase tracking-wider text-zinc-500">
                      {t('common:diagnostics.sidecarSupervisor')}
                    </div>
                    <div className="mt-1 font-mono text-zinc-800 dark:text-zinc-200">
                      {info
                        ? t('common:diagnostics.sidecarSummary', {
                            state: info.sidecar.running
                              ? t('common:status.running')
                              : t('common:status.stopped'),
                            port: info.sidecar.port,
                            pid: info.sidecar.pid ?? t('common:status.none'),
                            restarts: restartsLabel,
                          })
                        : t('common:status.loading')}
                    </div>
                  </div>
                  <div className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-900/50">
                    <div className="text-xs uppercase tracking-wider text-zinc-500">
                      {t('common:diagnostics.engineRpcHealth')}
                    </div>
                    <div className={engineStatusClass}>
                      {health
                        ? t('common:diagnostics.engineSummary', {
                            status: engineStatusLabel,
                            version: health.version,
                            pid: health.pid,
                          })
                        : t('common:status.checking')}
                    </div>
                  </div>
                </div>
              </section>
            )}
          </div>
        ) : activeTab?.id === 'models' ? (
          <ModelsWorkspace
            telemetry={telemetry}
            onNavigateTab={setActiveTabId}
            downloads={hfDownloads}
            completedDownloadSeq={completedDownloadSeq}
            focusModelRequest={focusModelRequest}
            onStartDownload={handleStartHfDownload}
            onPauseDownload={handlePauseHfDownload}
            onCancelDownload={handleCancelHfDownload}
          />
        ) : activeTab?.id === 'chats' ? (
          <ChatsWorkspace onNavigateTab={setActiveTabId} />
        ) : (
          activeTab && <WorkspacePlaceholder tab={activeTab} />
        )}
      </main>

      <DownloadToastContainer
        toasts={downloadToasts}
        onDismiss={dismissDownloadToast}
        onOpenModel={handleOpenModelFromToast}
      />

      <CommandPalette
        open={paletteOpen}
        items={commandItems}
        onClose={() => setPaletteOpen(false)}
      />
    </div>
  );
}

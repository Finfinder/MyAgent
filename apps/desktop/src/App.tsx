import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation } from 'react-i18next';
import {
  LanguagePreferencesSchema,
  SidebarLayoutSchema,
  type EngineHealth,
  type LanguagePreferences,
  type SidecarStatus,
  type SidebarLayout,
} from '@myagent/shared';
import { setUiLanguage } from './i18n';
import {
  createDefaultSidebarLayout,
  navRegistry,
  reorderSidebarLayout,
  toggleTabVisibility,
  type NavTabDefinition,
} from './navigation/NavRegistry';
import { Sidebar } from './components/layout/Sidebar';
import { WorkspacePlaceholder } from './components/layout/WorkspacePlaceholder';
import { LanguageSettingsCard } from './components/settings/LanguageSettingsCard';
import { SidebarPreferencesCard } from './components/settings/SidebarPreferencesCard';

interface BootstrapInfo {
  dataDir: string;
  dbPath: string;
  sidecar: SidecarStatus;
}

interface ErrorState {
  key: 'bootstrapFailed' | 'preferencesSaveFailed';
  message: string;
}

const DEFAULT_PREFERENCES: LanguagePreferences = {
  uiLanguage: 'pl',
  aiLanguage: 'auto',
};

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function App() {
  const { t } = useTranslation(['common', 'errors', 'nav']);
  const [info, setInfo] = useState<BootstrapInfo | null>(null);
  const [health, setHealth] = useState<EngineHealth | null>(null);
  const [preferences, setPreferences] = useState<LanguagePreferences>(DEFAULT_PREFERENCES);
  const [sidebarLayout, setSidebarLayout] = useState<SidebarLayout>(() =>
    createDefaultSidebarLayout(),
  );
  const sidebarLayoutRef = useRef<SidebarLayout>(sidebarLayout);
  const layoutQueueRef = useRef<Promise<void>>(Promise.resolve());
  const pendingLayoutWritesRef = useRef(0);
  const [layoutSaving, setLayoutSaving] = useState(false);
  const [activeTabId, setActiveTabId] = useState<string>('settings');
  const [registryVersion, setRegistryVersion] = useState(0);
  const [hydrated, setHydrated] = useState(() => !isTauriRuntime());
  const [errorState, setErrorState] = useState<ErrorState | null>(null);

  useEffect(() => navRegistry.subscribe(() => setRegistryVersion((v) => v + 1)), []);

  useEffect(() => {
    let active = true;
    const load = async () => {
      if (!isTauriRuntime()) {
        return;
      }
      try {
        const [bootstrap, storedPrefs, storedLayout] = await Promise.all([
          invoke<BootstrapInfo>('get_bootstrap_info'),
          invoke<LanguagePreferences>('get_language_preferences'),
          invoke<SidebarLayout>('get_sidebar_layout'),
        ]);
        if (!active) return;

        setInfo(bootstrap);
        const parsedPrefs = LanguagePreferencesSchema.parse(storedPrefs);
        setPreferences(parsedPrefs);
        await setUiLanguage(parsedPrefs.uiLanguage);

        const parsedLayout = SidebarLayoutSchema.parse(storedLayout);
        sidebarLayoutRef.current = parsedLayout;
        setSidebarLayout(parsedLayout);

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

  // Keep registryVersion referenced so plugin tab updates trigger re-render cleanly.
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

    // Keep the queue alive even if a write fails so subsequent mutations still run.
    layoutQueueRef.current = run.catch(() => {});
    return run;
  };

  const handleUpdatePreferences = async (next: LanguagePreferences) => {
    setErrorState(null);

    if (isTauriRuntime()) {
      try {
        await invoke<LanguagePreferences>('set_language_preferences', { preferences: next });
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        setErrorState({ key: 'preferencesSaveFailed', message });
        throw err;
      }
    }

    setPreferences(next);
    await setUiLanguage(next.uiLanguage);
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
      ? 'mt-1 font-mono text-amber-400'
      : 'mt-1 font-mono text-emerald-400';

  return (
    <div className="flex h-screen overflow-hidden bg-zinc-950 text-zinc-100">
      <Sidebar
        tabs={visibleTabs}
        activeTabId={activeTab?.id ?? 'settings'}
        collapsed={sidebarLayout.collapsed}
        collapseDisabled={!hydrated || layoutSaving}
        reorderDisabled={!hydrated || layoutSaving}
        onSelectTab={setActiveTabId}
        onToggleCollapse={handleToggleCollapse}
        onReorderTabs={handleReorderTabs}
      />

      <main className="flex-1 overflow-y-auto">
        {activeTab?.id === 'settings' ? (
          <div className="mx-auto max-w-3xl space-y-5 p-8">
            <div className="flex items-start justify-between gap-4">
              <div>
                <h1 className="text-2xl font-semibold tracking-tight text-white">
                  {t('nav:tabs.settings.label')}
                </h1>
                <p className="mt-1 text-sm text-zinc-400">{t('common:subtitle')}</p>
              </div>
              <span className="shrink-0 rounded-full border border-zinc-700 bg-zinc-800/80 px-3 py-1 text-xs font-medium text-zinc-300">
                {t('common:phaseBadge')}
              </span>
            </div>

            {errorState && (
              <div className="rounded-lg border border-red-900/60 bg-red-950/40 p-3 text-sm text-red-300">
                {t(`errors:${errorState.key}`, { message: errorState.message })}
              </div>
            )}

            <LanguageSettingsCard
              preferences={preferences}
              disabled={!hydrated}
              onUpdate={handleUpdatePreferences}
            />

            <SidebarPreferencesCard
              tabs={allTabs}
              layout={sidebarLayout}
              disabled={!hydrated || layoutSaving}
              onToggleVisibility={handleToggleVisibility}
              onResetLayout={handleResetLayout}
            />

            <div className="grid gap-3 text-sm">
              <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3">
                <div className="text-xs uppercase tracking-wider text-zinc-500">
                  {t('common:diagnostics.dataDirectory')}
                </div>
                <div className="mt-1 font-mono text-zinc-200">
                  {info?.dataDir ?? t('common:status.loading')}
                </div>
              </div>
              <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3">
                <div className="text-xs uppercase tracking-wider text-zinc-500">
                  {t('common:diagnostics.sqliteDatabase')}
                </div>
                <div className="mt-1 font-mono text-zinc-200">
                  {info?.dbPath ?? t('common:status.loading')}
                </div>
              </div>
              <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3">
                <div className="text-xs uppercase tracking-wider text-zinc-500">
                  {t('common:diagnostics.sidecarSupervisor')}
                </div>
                <div className="mt-1 font-mono text-zinc-200">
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
              <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3">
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
          </div>
        ) : (
          activeTab && <WorkspacePlaceholder tab={activeTab} />
        )}
      </main>
    </div>
  );
}

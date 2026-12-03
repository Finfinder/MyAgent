import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation } from 'react-i18next';
import {
  LanguagePreferencesSchema,
  type EngineHealth,
  type LanguagePreferences,
  type SidecarStatus,
} from '@myagent/shared';
import { setUiLanguage } from './i18n';
import { LanguageSettingsCard } from './components/settings/LanguageSettingsCard';

interface BootstrapInfo {
  dataDir: string;
  dbPath: string;
  sidecar: SidecarStatus;
}

const DEFAULT_PREFERENCES: LanguagePreferences = {
  uiLanguage: 'pl',
  aiLanguage: 'auto',
};

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function App() {
  const { t } = useTranslation(['common', 'errors']);
  const [info, setInfo] = useState<BootstrapInfo | null>(null);
  const [health, setHealth] = useState<EngineHealth | null>(null);
  const [preferences, setPreferences] = useState<LanguagePreferences>(DEFAULT_PREFERENCES);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const load = async () => {
      if (!isTauriRuntime()) {
        return;
      }
      try {
        const [bootstrap, storedPrefs] = await Promise.all([
          invoke<BootstrapInfo>('get_bootstrap_info'),
          invoke<LanguagePreferences>('get_language_preferences'),
        ]);
        if (!active) return;

        setInfo(bootstrap);
        const parsedPrefs = LanguagePreferencesSchema.parse(storedPrefs);
        setPreferences(parsedPrefs);
        await setUiLanguage(parsedPrefs.uiLanguage);

        const engineHealth = await invoke<EngineHealth>('ping_engine');
        if (!active) return;
        setHealth(engineHealth);
      } catch (err) {
        if (!active) return;
        const message = err instanceof Error ? err.message : String(err);
        setError(t('errors:bootstrapFailed', { message }));
      }
    };
    void load();
    return () => {
      active = false;
    };
  }, [t]);

  const handleUpdatePreferences = async (next: LanguagePreferences) => {
    setPreferences(next);
    await setUiLanguage(next.uiLanguage);

    if (!isTauriRuntime()) {
      return;
    }

    try {
      await invoke<LanguagePreferences>('set_language_preferences', { preferences: next });
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      setError(t('errors:preferencesSaveFailed', { message }));
    }
  };

  const restartsLabel = info
    ? t('common:plurals.restarts', { count: info.sidecar.restartCount })
    : '';

  return (
    <main className="flex min-h-screen flex-col items-center justify-center p-8">
      <div className="w-full max-w-2xl space-y-5 rounded-2xl border border-zinc-800 bg-zinc-900/70 p-6 shadow-xl">
        <div className="flex items-start justify-between gap-4">
          <div>
            <h1 className="text-2xl font-semibold tracking-tight text-white">
              {t('common:appName')}
            </h1>
            <p className="mt-1 text-sm text-zinc-400">{t('common:subtitle')}</p>
          </div>
          <span className="shrink-0 rounded-full border border-zinc-700 bg-zinc-800/80 px-3 py-1 text-xs font-medium text-zinc-300">
            {t('common:phaseBadge')}
          </span>
        </div>

        {error && (
          <div className="rounded-lg border border-red-900/60 bg-red-950/40 p-3 text-sm text-red-300">
            {error}
          </div>
        )}

        <LanguageSettingsCard preferences={preferences} onUpdate={handleUpdatePreferences} />

        <div className="grid gap-3 text-sm">
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-3">
            <div className="text-xs uppercase tracking-wider text-zinc-500">
              {t('common:diagnostics.dataDirectory')}
            </div>
            <div className="mt-1 font-mono text-zinc-200">
              {info?.dataDir ?? t('common:status.loading')}
            </div>
          </div>
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-3">
            <div className="text-xs uppercase tracking-wider text-zinc-500">
              {t('common:diagnostics.sqliteDatabase')}
            </div>
            <div className="mt-1 font-mono text-zinc-200">
              {info?.dbPath ?? t('common:status.loading')}
            </div>
          </div>
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-3">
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
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-3">
            <div className="text-xs uppercase tracking-wider text-zinc-500">
              {t('common:diagnostics.engineRpcHealth')}
            </div>
            <div className="mt-1 font-mono text-emerald-400">
              {health
                ? t('common:diagnostics.engineSummary', {
                    status: t('common:status.healthy'),
                    version: health.version,
                    pid: health.pid,
                  })
                : t('common:status.checking')}
            </div>
          </div>
        </div>
      </div>
    </main>
  );
}

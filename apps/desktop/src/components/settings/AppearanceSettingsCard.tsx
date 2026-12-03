import { Moon, Sun } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ThemeMode } from '@myagent/shared';

interface AppearanceSettingsCardProps {
  theme: ThemeMode;
  disabled?: boolean;
  onChangeTheme: (theme: ThemeMode) => Promise<void>;
}

export function AppearanceSettingsCard({
  theme,
  disabled = false,
  onChangeTheme,
}: AppearanceSettingsCardProps) {
  const { t } = useTranslation('settings');
  const [saving, setSaving] = useState(false);
  const [savedNotice, setSavedNotice] = useState(false);

  const isDisabled = disabled || saving;

  const handleSelect = async (next: ThemeMode) => {
    if (next === theme) {
      return;
    }
    setSaving(true);
    setSavedNotice(false);
    try {
      await onChangeTheme(next);
      setSavedNotice(true);
    } catch {
      setSavedNotice(false);
    } finally {
      setSaving(false);
    }
  };

  return (
    <section className="rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h2 className="text-base font-medium text-zinc-900 dark:text-white">
            {t('appearance.sectionTitle')}
          </h2>
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
            {t('appearance.sectionDescription')}
          </p>
        </div>
        {savedNotice && (
          <span className="rounded-md border border-emerald-300 bg-emerald-50 px-2 py-0.5 text-xs text-emerald-700 dark:border-emerald-800/60 dark:bg-emerald-950/50 dark:text-emerald-300">
            {t('appearance.savedNotice')}
          </span>
        )}
      </div>

      <div className="mt-4">
        <span className="block text-xs font-medium uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
          {t('appearance.themeLabel')}
        </span>
        <div className="mt-2 inline-flex gap-2">
          <button
            type="button"
            disabled={isDisabled}
            aria-pressed={theme === 'dark'}
            onClick={() => void handleSelect('dark')}
            className={`inline-flex items-center gap-2 rounded-lg border px-3.5 py-2 text-sm font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
              theme === 'dark'
                ? 'border-indigo-500/60 bg-indigo-600/15 text-indigo-700 dark:text-indigo-200'
                : 'border-zinc-300 bg-zinc-50 text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800'
            }`}
          >
            <Moon className="h-4 w-4" />
            {t('appearance.dark')}
          </button>
          <button
            type="button"
            disabled={isDisabled}
            aria-pressed={theme === 'light'}
            onClick={() => void handleSelect('light')}
            className={`inline-flex items-center gap-2 rounded-lg border px-3.5 py-2 text-sm font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
              theme === 'light'
                ? 'border-indigo-500/60 bg-indigo-600/15 text-indigo-700 dark:text-indigo-200'
                : 'border-zinc-300 bg-zinc-50 text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800'
            }`}
          >
            <Sun className="h-4 w-4" />
            {t('appearance.light')}
          </button>
        </div>
      </div>
    </section>
  );
}

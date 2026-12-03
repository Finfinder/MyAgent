import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { AiResponseLanguage, LanguagePreferences, SupportedLanguage } from '@myagent/shared';

interface LanguageSettingsCardProps {
  preferences: LanguagePreferences;
  disabled?: boolean;
  onUpdate: (next: LanguagePreferences) => Promise<void>;
}

export function LanguageSettingsCard({
  preferences,
  disabled = false,
  onUpdate,
}: LanguageSettingsCardProps) {
  const { t } = useTranslation('settings');
  const [saving, setSaving] = useState(false);
  const [savedNotice, setSavedNotice] = useState(false);

  const isDisabled = disabled || saving;

  const handleUiLanguageChange = async (uiLanguage: SupportedLanguage) => {
    setSaving(true);
    setSavedNotice(false);
    try {
      await onUpdate({ ...preferences, uiLanguage });
      setSavedNotice(true);
    } catch {
      setSavedNotice(false);
    } finally {
      setSaving(false);
    }
  };

  const handleAiLanguageChange = async (aiLanguage: AiResponseLanguage) => {
    setSaving(true);
    setSavedNotice(false);
    try {
      await onUpdate({ ...preferences, aiLanguage });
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
            {t('language.sectionTitle')}
          </h2>
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
            {t('language.sectionDescription')}
          </p>
        </div>
        {savedNotice && (
          <span className="rounded-md border border-emerald-300 bg-emerald-50 px-2 py-0.5 text-xs text-emerald-700 dark:border-emerald-800/60 dark:bg-emerald-950/50 dark:text-emerald-300">
            {t('language.savedNotice')}
          </span>
        )}
      </div>

      <div className="mt-4 grid gap-4 sm:grid-cols-2">
        <div>
          <label
            htmlFor="ui-language-select"
            className="block text-xs font-medium uppercase tracking-wider text-zinc-500 dark:text-zinc-400"
          >
            {t('language.uiLanguageLabel')}
          </label>
          <select
            id="ui-language-select"
            disabled={isDisabled}
            value={preferences.uiLanguage}
            onChange={(e) => void handleUiLanguageChange(e.target.value as SupportedLanguage)}
            className="mt-1.5 w-full rounded-lg border border-zinc-300 bg-zinc-50 px-3 py-2 text-sm text-zinc-900 focus:border-indigo-500 focus:outline-none dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
          >
            <option value="pl">{t('language.options.pl')}</option>
            <option value="en">{t('language.options.en')}</option>
          </select>
          <p className="mt-1.5 text-xs text-zinc-500">{t('language.uiLanguageHint')}</p>
        </div>

        <div>
          <label
            htmlFor="ai-language-select"
            className="block text-xs font-medium uppercase tracking-wider text-zinc-500 dark:text-zinc-400"
          >
            {t('language.aiLanguageLabel')}
          </label>
          <select
            id="ai-language-select"
            disabled={isDisabled}
            value={preferences.aiLanguage}
            onChange={(e) => void handleAiLanguageChange(e.target.value as AiResponseLanguage)}
            className="mt-1.5 w-full rounded-lg border border-zinc-300 bg-zinc-50 px-3 py-2 text-sm text-zinc-900 focus:border-indigo-500 focus:outline-none dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
          >
            <option value="auto">{t('language.options.auto')}</option>
            <option value="pl">{t('language.options.pl')}</option>
            <option value="en">{t('language.options.en')}</option>
          </select>
          <p className="mt-1.5 text-xs text-zinc-500">{t('language.aiLanguageHint')}</p>
        </div>
      </div>
    </section>
  );
}

import { RotateCcw } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { SidebarLayout } from '@myagent/shared';
import type { NavTabDefinition } from '../../navigation/NavRegistry';

interface SidebarPreferencesCardProps {
  tabs: NavTabDefinition[];
  layout: SidebarLayout;
  disabled?: boolean;
  onToggleVisibility: (tab: NavTabDefinition) => Promise<void>;
  onResetLayout: () => Promise<void>;
}

export function SidebarPreferencesCard({
  tabs,
  layout,
  disabled = false,
  onToggleVisibility,
  onResetLayout,
}: SidebarPreferencesCardProps) {
  const { t } = useTranslation(['settings', 'nav']);
  const [saving, setSaving] = useState(false);
  const [savedNotice, setSavedNotice] = useState(false);

  const hiddenSet = new Set(layout.hiddenIds);
  const isDisabled = disabled || saving;

  const handleToggle = async (tab: NavTabDefinition) => {
    setSaving(true);
    setSavedNotice(false);
    try {
      await onToggleVisibility(tab);
      setSavedNotice(true);
    } catch {
      setSavedNotice(false);
    } finally {
      setSaving(false);
    }
  };

  const handleReset = async () => {
    setSaving(true);
    setSavedNotice(false);
    try {
      await onResetLayout();
      setSavedNotice(true);
    } catch {
      setSavedNotice(false);
    } finally {
      setSaving(false);
    }
  };

  return (
    <section className="rounded-xl border border-zinc-800 bg-zinc-950/70 p-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="text-base font-medium text-white">
            {t('settings:sidebar.sectionTitle')}
          </h2>
          <p className="mt-1 text-xs text-zinc-400">{t('settings:sidebar.sectionDescription')}</p>
        </div>
        <div className="flex items-center gap-2">
          {savedNotice && (
            <span className="rounded-md border border-emerald-800/60 bg-emerald-950/50 px-2 py-0.5 text-xs text-emerald-300">
              {t('settings:sidebar.savedNotice')}
            </span>
          )}
          <button
            type="button"
            disabled={isDisabled}
            onClick={() => void handleReset()}
            className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-zinc-800 disabled:opacity-50"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            {t('settings:sidebar.resetButton')}
          </button>
        </div>
      </div>

      <div className="mt-4 grid gap-2 sm:grid-cols-2">
        {tabs.map((tab) => {
          const Icon = tab.icon;
          const isHidden = tab.canHide && hiddenSet.has(tab.id);
          const label = tab.labelKey ? t(`nav:${tab.labelKey}`) : (tab.customLabel ?? tab.id);

          return (
            <div
              key={tab.id}
              className="flex items-center justify-between rounded-lg border border-zinc-800/80 bg-zinc-900/50 px-3 py-2"
            >
              <div className="flex items-center gap-2.5">
                <Icon className="h-4 w-4 text-zinc-400" />
                <span className="text-sm text-zinc-200">{label}</span>
              </div>
              {tab.canHide ? (
                <button
                  type="button"
                  disabled={isDisabled}
                  aria-label={t('settings:sidebar.toggleTabVisibility', { label })}
                  aria-pressed={!isHidden}
                  onClick={() => void handleToggle(tab)}
                  className={`rounded-md px-2.5 py-1 text-xs font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
                    isHidden
                      ? 'border border-zinc-700 bg-zinc-950 text-zinc-400 hover:text-zinc-200'
                      : 'border border-indigo-500/40 bg-indigo-950/50 text-indigo-300 hover:bg-indigo-900/50'
                  }`}
                >
                  {isHidden
                    ? t('settings:sidebar.hiddenLabel')
                    : t('settings:sidebar.visibleLabel')}
                </button>
              ) : (
                <span className="rounded-md border border-zinc-800 bg-zinc-950 px-2 py-0.5 text-xs text-zinc-500">
                  {t('settings:sidebar.requiredBadge')}
                </span>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}

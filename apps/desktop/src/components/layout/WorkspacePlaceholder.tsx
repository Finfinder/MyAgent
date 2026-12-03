import { useTranslation } from 'react-i18next';
import type { CoreNavTabId } from '@myagent/shared';
import type { NavTabDefinition } from '../../navigation/NavRegistry';

interface WorkspacePlaceholderProps {
  tab: NavTabDefinition;
}

export function WorkspacePlaceholder({ tab }: WorkspacePlaceholderProps) {
  const { t } = useTranslation('nav');
  const Icon = tab.icon;

  if (tab.render) {
    const CustomView = tab.render;
    return <CustomView />;
  }

  const coreId = tab.source === 'core' ? (tab.id as CoreNavTabId) : null;
  const title = coreId ? t(`tabs.${coreId}.label`) : (tab.customLabel ?? tab.id);
  const description = coreId ? t(`tabs.${coreId}.description`) : '';
  const targetPhase = coreId ? t(`tabs.${coreId}.targetPhase`) : '';

  return (
    <div className="flex h-full flex-col items-center justify-center p-8">
      <div className="w-full max-w-xl rounded-2xl border border-zinc-200 bg-white p-8 text-center shadow-lg dark:border-zinc-800 dark:bg-zinc-900/60">
        <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-xl border border-zinc-200 bg-zinc-100 text-indigo-600 dark:border-zinc-700 dark:bg-zinc-800/80 dark:text-indigo-300">
          <Icon className="h-6 w-6" />
        </div>
        <h1 className="mt-4 text-2xl font-semibold tracking-tight text-zinc-900 dark:text-white">
          {title}
        </h1>
        {targetPhase && (
          <span className="mt-2 inline-block rounded-full border border-indigo-500/30 bg-indigo-50 px-3 py-0.5 text-xs font-medium text-indigo-700 dark:bg-indigo-950/40 dark:text-indigo-300">
            {t('placeholder.plannedBadge', { phase: targetPhase })}
          </span>
        )}
        {description && <p className="mt-3 text-sm text-zinc-600 dark:text-zinc-400">{description}</p>}
        <p className="mt-4 text-xs text-zinc-500">{t('placeholder.readyNote')}</p>
      </div>
    </div>
  );
}

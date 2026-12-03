import { PanelLeftClose, PanelLeftOpen } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { NavTabDefinition } from '../../navigation/NavRegistry';

interface SidebarProps {
  tabs: NavTabDefinition[];
  activeTabId: string;
  collapsed: boolean;
  collapseDisabled?: boolean;
  onSelectTab: (tabId: string) => void;
  onToggleCollapse: () => void;
}

export function Sidebar({
  tabs,
  activeTabId,
  collapsed,
  collapseDisabled = false,
  onSelectTab,
  onToggleCollapse,
}: SidebarProps) {
  const { t } = useTranslation(['common', 'nav']);

  const resolveLabel = (tab: NavTabDefinition) =>
    tab.labelKey ? t(`nav:${tab.labelKey}`) : (tab.customLabel ?? tab.id);

  return (
    <aside
      aria-label={t('nav:sidebar.coreSection')}
      className={`flex shrink-0 flex-col border-r border-zinc-800 bg-zinc-950/90 transition-all duration-150 ${
        collapsed ? 'w-16' : 'w-60'
      }`}
    >
      <div className="flex h-14 items-center justify-between border-b border-zinc-800/80 px-3">
        {!collapsed && (
          <span className="truncate text-base font-semibold tracking-tight text-white">
            {t('common:appName')}
          </span>
        )}
        <button
          type="button"
          disabled={collapseDisabled}
          onClick={onToggleCollapse}
          title={collapsed ? t('nav:sidebar.expand') : t('nav:sidebar.collapse')}
          aria-label={collapsed ? t('nav:sidebar.expand') : t('nav:sidebar.collapse')}
          className="ml-auto rounded-lg p-1.5 text-zinc-400 transition-colors hover:bg-zinc-800 hover:text-zinc-100 disabled:cursor-not-allowed disabled:opacity-50"
        >
          {collapsed ? <PanelLeftOpen className="h-4 w-4" /> : <PanelLeftClose className="h-4 w-4" />}
        </button>
      </div>

      <nav className="flex-1 space-y-1 overflow-y-auto p-2">
        {tabs.map((tab) => {
          const Icon = tab.icon;
          const isActive = tab.id === activeTabId;
          const label = resolveLabel(tab);
          return (
            <button
              key={tab.id}
              type="button"
              onClick={() => onSelectTab(tab.id)}
              title={collapsed ? label : undefined}
              aria-current={isActive ? 'page' : undefined}
              className={`flex w-full items-center gap-3 rounded-lg px-2.5 py-2 text-sm font-medium transition-colors ${
                isActive
                  ? 'bg-indigo-600/20 text-indigo-300 ring-1 ring-indigo-500/40'
                  : 'text-zinc-400 hover:bg-zinc-900 hover:text-zinc-100'
              } ${collapsed ? 'justify-center' : ''}`}
            >
              <Icon className="h-4 w-4 shrink-0" />
              {!collapsed && <span className="truncate">{label}</span>}
            </button>
          );
        })}
      </nav>
    </aside>
  );
}

import {
  DndContext,
  KeyboardSensor,
  PointerSensor,
  closestCenter,
  useSensor,
  useSensors,
  type Announcements,
  type DragEndEvent,
} from '@dnd-kit/core';
import { restrictToVerticalAxis } from '@dnd-kit/modifiers';
import {
  SortableContext,
  sortableKeyboardCoordinates,
  useSortable,
  verticalListSortingStrategy,
} from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { GripVertical, PanelLeftClose, PanelLeftOpen, Search } from 'lucide-react';
import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { HardwareTelemetry } from '@myagent/shared';
import type { NavTabDefinition } from '../../navigation/NavRegistry';
import { TelemetryFooter } from './TelemetryFooter';

interface SidebarProps {
  tabs: NavTabDefinition[];
  activeTabId: string;
  collapsed: boolean;
  collapseDisabled?: boolean;
  reorderDisabled?: boolean;
  telemetry: HardwareTelemetry | null;
  onSelectTab: (tabId: string) => void;
  onToggleCollapse: () => void;
  onReorderTabs: (activeId: string, overId: string) => void;
  onOpenCommandPalette: () => void;
}

interface SortableSidebarItemProps {
  tab: NavTabDefinition;
  label: string;
  isActive: boolean;
  collapsed: boolean;
  reorderDisabled: boolean;
  dragHandleLabel: string;
  onSelectTab: (tabId: string) => void;
}

function SortableSidebarItem({
  tab,
  label,
  isActive,
  collapsed,
  reorderDisabled,
  dragHandleLabel,
  onSelectTab,
}: SortableSidebarItemProps) {
  const Icon = tab.icon;
  const {
    attributes,
    listeners,
    setNodeRef,
    setActivatorNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({
    id: tab.id,
    disabled: reorderDisabled,
  });

  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
  };

  return (
    <div
      ref={setNodeRef}
      style={style}
      onPointerDown={
        reorderDisabled ? undefined : (event) => listeners?.onPointerDown?.(event)
      }
      className={`group relative flex select-none touch-none items-center rounded-lg transition-colors ${
        isDragging
          ? 'z-20 bg-white/95 opacity-85 shadow-lg ring-1 ring-indigo-500/70 dark:bg-zinc-900/95'
          : isActive
            ? 'bg-indigo-600/15 text-indigo-700 ring-1 ring-indigo-500/40 dark:bg-indigo-600/20 dark:text-indigo-300'
            : 'text-zinc-600 hover:bg-zinc-200/70 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-900 dark:hover:text-zinc-100'
      }`}
    >
      <button
        type="button"
        onClick={() => onSelectTab(tab.id)}
        title={collapsed ? label : undefined}
        aria-current={isActive ? 'page' : undefined}
        className={`flex min-w-0 flex-1 items-center gap-3 rounded-lg px-2.5 py-2 text-sm font-medium focus:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
          collapsed ? 'justify-center' : 'pr-1'
        }`}
      >
        <Icon className="h-4 w-4 shrink-0" />
        {!collapsed && <span className="truncate">{label}</span>}
      </button>

      <button
        ref={setActivatorNodeRef}
        type="button"
        aria-label={dragHandleLabel}
        title={dragHandleLabel}
        {...attributes}
        aria-disabled={reorderDisabled || attributes['aria-disabled']}
        onKeyDown={reorderDisabled ? undefined : (event) => listeners?.onKeyDown?.(event)}
        className={
          collapsed
            ? 'sr-only rounded p-1 text-zinc-500 focus:not-sr-only focus:absolute focus:right-0.5 focus:top-0.5 focus:bg-white focus:text-zinc-900 focus:ring-2 focus:ring-indigo-500 dark:text-zinc-400 dark:focus:bg-zinc-900 dark:focus:text-zinc-100'
            : `mr-1 shrink-0 rounded p-1 text-zinc-400 transition-opacity hover:bg-zinc-200 hover:text-zinc-800 focus:opacity-100 focus:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 dark:text-zinc-500 dark:hover:bg-zinc-800 dark:hover:text-zinc-200 ${
                reorderDisabled
                  ? 'cursor-not-allowed opacity-0'
                  : 'cursor-grab opacity-0 active:cursor-grabbing group-hover:opacity-100'
              }`
        }
      >
        <GripVertical className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}

export function Sidebar({
  tabs,
  activeTabId,
  collapsed,
  collapseDisabled = false,
  reorderDisabled = false,
  telemetry,
  onSelectTab,
  onToggleCollapse,
  onReorderTabs,
  onOpenCommandPalette,
}: SidebarProps) {
  const { t } = useTranslation(['common', 'nav']);

  const sensors = useSensors(
    useSensor(PointerSensor, {
      activationConstraint: { distance: 6 },
    }),
    useSensor(KeyboardSensor, {
      coordinateGetter: sortableKeyboardCoordinates,
    }),
  );

  const labelById = useMemo(() => {
    const map = new Map<string, string>();
    for (const tab of tabs) {
      map.set(tab.id, tab.labelKey ? t(`nav:${tab.labelKey}`) : (tab.customLabel ?? tab.id));
    }
    return map;
  }, [tabs, t]);

  const tabIds = useMemo(() => tabs.map((tab) => tab.id), [tabs]);

  const announcements: Announcements = useMemo(
    () => ({
      onDragStart({ active }) {
        const label = labelById.get(String(active.id)) ?? String(active.id);
        return t('nav:sidebar.dnd.pickedUp', { label });
      },
      onDragOver({ active, over }) {
        if (!over) return undefined;
        const activeLabel = labelById.get(String(active.id)) ?? String(active.id);
        const overLabel = labelById.get(String(over.id)) ?? String(over.id);
        return t('nav:sidebar.dnd.movedOver', { active: activeLabel, over: overLabel });
      },
      onDragEnd({ active, over }) {
        const activeLabel = labelById.get(String(active.id)) ?? String(active.id);
        if (!over || active.id === over.id) {
          return t('nav:sidebar.dnd.droppedUnchanged', { label: activeLabel });
        }
        const overLabel = labelById.get(String(over.id)) ?? String(over.id);
        return t('nav:sidebar.dnd.dropped', { active: activeLabel, over: overLabel });
      },
      onDragCancel({ active }) {
        const label = labelById.get(String(active.id)) ?? String(active.id);
        return t('nav:sidebar.dnd.cancelled', { label });
      },
    }),
    [labelById, t],
  );

  const handleDragEnd = (event: DragEndEvent) => {
    if (reorderDisabled) {
      return;
    }
    const { active, over } = event;
    if (!over || active.id === over.id) {
      return;
    }
    onReorderTabs(String(active.id), String(over.id));
  };

  return (
    <aside
      aria-label={t('nav:sidebar.coreSection')}
      className={`flex shrink-0 flex-col border-r border-zinc-200 bg-zinc-50 transition-all duration-150 dark:border-zinc-800 dark:bg-zinc-950/90 ${
        collapsed ? 'w-16' : 'w-60'
      }`}
    >
      <div className="flex h-14 items-center justify-between border-b border-zinc-200 px-3 dark:border-zinc-800/80">
        {!collapsed && (
          <span className="truncate text-base font-semibold tracking-tight text-zinc-900 dark:text-white">
            {t('common:appName')}
          </span>
        )}
        <button
          type="button"
          disabled={collapseDisabled}
          onClick={onToggleCollapse}
          title={collapsed ? t('nav:sidebar.expand') : t('nav:sidebar.collapse')}
          aria-label={collapsed ? t('nav:sidebar.expand') : t('nav:sidebar.collapse')}
          className="ml-auto rounded-lg p-1.5 text-zinc-500 transition-colors hover:bg-zinc-200 hover:text-zinc-900 disabled:cursor-not-allowed disabled:opacity-50 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-100"
        >
          {collapsed ? <PanelLeftOpen className="h-4 w-4" /> : <PanelLeftClose className="h-4 w-4" />}
        </button>
      </div>

      {/* Command Palette Trigger */}
      <div className="px-2 pt-2">
        <button
          type="button"
          onClick={onOpenCommandPalette}
          title={t('common:commandPalette.triggerLabel')}
          aria-label={t('common:commandPalette.triggerLabel')}
          className={`flex w-full items-center gap-2 rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 text-xs text-zinc-500 transition-colors hover:border-zinc-300 hover:text-zinc-800 dark:border-zinc-800 dark:bg-zinc-900/70 dark:text-zinc-400 dark:hover:border-zinc-700 dark:hover:text-zinc-200 ${
            collapsed ? 'justify-center' : 'justify-between'
          }`}
        >
          <span className="inline-flex items-center gap-2 truncate">
            <Search className="h-3.5 w-3.5 shrink-0" />
            {!collapsed && <span className="truncate">{t('common:commandPalette.triggerLabel')}</span>}
          </span>
          {!collapsed && (
            <kbd className="rounded border border-zinc-200 bg-zinc-100 px-1 py-0.5 font-mono text-[10px] text-zinc-500 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-400">
              {t('common:commandPalette.shortcut')}
            </kbd>
          )}
        </button>
      </div>

      <nav className="flex-1 space-y-1 overflow-y-auto p-2">
        <DndContext
          sensors={sensors}
          collisionDetection={closestCenter}
          modifiers={[restrictToVerticalAxis]}
          accessibility={{
            announcements,
            screenReaderInstructions: {
              draggable: t('nav:sidebar.dnd.instructions'),
            },
          }}
          onDragEnd={handleDragEnd}
        >
          <SortableContext items={tabIds} strategy={verticalListSortingStrategy}>
            {tabs.map((tab) => {
              const label = labelById.get(tab.id) ?? tab.id;
              return (
                <SortableSidebarItem
                  key={tab.id}
                  tab={tab}
                  label={label}
                  isActive={tab.id === activeTabId}
                  collapsed={collapsed}
                  reorderDisabled={reorderDisabled}
                  dragHandleLabel={t('nav:sidebar.dragHandleLabel', { label })}
                  onSelectTab={onSelectTab}
                />
              );
            })}
          </SortableContext>
        </DndContext>
      </nav>

      <TelemetryFooter telemetry={telemetry} collapsed={collapsed} />
    </aside>
  );
}

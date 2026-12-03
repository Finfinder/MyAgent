import type { ComponentType } from 'react';
import {
  Bot,
  Boxes,
  Database,
  FolderKanban,
  Image as ImageIcon,
  Kanban,
  Languages,
  MessageSquare,
  Puzzle,
  Settings,
  Video,
  type LucideIcon,
} from 'lucide-react';
import type { CoreNavTabId, SidebarLayout } from '@myagent/shared';

export interface NavTabDefinition {
  id: string;
  source: 'core' | 'plugin';
  pluginId?: string;
  /** Translation key in `nav` namespace for core tabs, or literal/i18n label for plugin tabs. */
  labelKey?: `tabs.${CoreNavTabId}.label`;
  customLabel?: string;
  icon: LucideIcon;
  canHide: boolean;
  render?: ComponentType;
}

export interface PluginNavRegistration {
  id: string;
  pluginId: string;
  label: string;
  icon?: LucideIcon;
  canHide?: boolean;
  render?: ComponentType;
}

export const CORE_NAV_TABS: readonly NavTabDefinition[] = [
  { id: 'models', source: 'core', labelKey: 'tabs.models.label', icon: Boxes, canHide: true },
  { id: 'chats', source: 'core', labelKey: 'tabs.chats.label', icon: MessageSquare, canHide: true },
  {
    id: 'projects',
    source: 'core',
    labelKey: 'tabs.projects.label',
    icon: FolderKanban,
    canHide: true,
  },
  { id: 'images', source: 'core', labelKey: 'tabs.images.label', icon: ImageIcon, canHide: true },
  { id: 'video', source: 'core', labelKey: 'tabs.video.label', icon: Video, canHide: true },
  {
    id: 'translator',
    source: 'core',
    labelKey: 'tabs.translator.label',
    icon: Languages,
    canHide: true,
  },
  { id: 'rag', source: 'core', labelKey: 'tabs.rag.label', icon: Database, canHide: true },
  { id: 'agents', source: 'core', labelKey: 'tabs.agents.label', icon: Bot, canHide: true },
  { id: 'kanban', source: 'core', labelKey: 'tabs.kanban.label', icon: Kanban, canHide: true },
  {
    id: 'settings',
    source: 'core',
    labelKey: 'tabs.settings.label',
    icon: Settings,
    canHide: false,
  },
] as const;

export const DEFAULT_TAB_ORDER: readonly string[] = CORE_NAV_TABS.map((t) => t.id);

export function createDefaultSidebarLayout(): SidebarLayout {
  return {
    order: [...DEFAULT_TAB_ORDER],
    hiddenIds: [],
    collapsed: false,
  };
}

/**
 * Registry managing core workspace tabs and dynamically registered plugin tabs.
 */
export class NavRegistry {
  private readonly coreTabs = new Map<string, NavTabDefinition>(
    CORE_NAV_TABS.map((tab) => [tab.id, tab]),
  );
  private readonly pluginTabs = new Map<string, NavTabDefinition>();
  private readonly listeners = new Set<() => void>();

  /** Registers or updates a plugin-provided navigation tab. */
  registerPluginTab(entry: PluginNavRegistration): () => void {
    if (this.coreTabs.has(entry.id)) {
      throw new Error(`Cannot override core tab id: ${entry.id}`);
    }
    const definition: NavTabDefinition = {
      id: entry.id,
      source: 'plugin',
      pluginId: entry.pluginId,
      customLabel: entry.label,
      icon: entry.icon ?? Puzzle,
      canHide: entry.canHide ?? true,
      render: entry.render,
    };
    this.pluginTabs.set(entry.id, definition);
    this.emit();
    return () => {
      if (this.pluginTabs.get(entry.id) === definition) {
        this.unregisterPluginTab(entry.id);
      }
    };
  }

  /** Removes a previously registered plugin tab. */
  unregisterPluginTab(tabId: string): void {
    if (this.pluginTabs.delete(tabId)) {
      this.emit();
    }
  }

  /** Returns a tab definition by id if registered. */
  getTab(tabId: string): NavTabDefinition | undefined {
    return this.coreTabs.get(tabId) ?? this.pluginTabs.get(tabId);
  }

  /** Returns all registered tabs ordered according to `layout.order`, appending any new tabs. */
  resolveAllTabs(layout: SidebarLayout): NavTabDefinition[] {
    const seen = new Set<string>();
    const ordered: NavTabDefinition[] = [];

    for (const id of layout.order) {
      const tab = this.getTab(id);
      if (tab && !seen.has(id)) {
        seen.add(id);
        ordered.push(tab);
      }
    }

    for (const tab of this.coreTabs.values()) {
      if (!seen.has(tab.id)) {
        seen.add(tab.id);
        ordered.push(tab);
      }
    }

    for (const tab of this.pluginTabs.values()) {
      if (!seen.has(tab.id)) {
        seen.add(tab.id);
        ordered.push(tab);
      }
    }

    return ordered;
  }

  /** Returns only visible tabs in user-configured order. */
  resolveVisibleTabs(layout: SidebarLayout): NavTabDefinition[] {
    const hidden = new Set(layout.hiddenIds);
    return this.resolveAllTabs(layout).filter((tab) => !tab.canHide || !hidden.has(tab.id));
  }

  /** Subscribes to plugin tab registration changes. */
  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private emit(): void {
    for (const listener of this.listeners) {
      listener();
    }
  }
}

export function toggleTabVisibility(layout: SidebarLayout, tab: NavTabDefinition): SidebarLayout {
  if (!tab.canHide) {
    return layout;
  }
  const hidden = new Set(layout.hiddenIds);
  if (hidden.has(tab.id)) {
    hidden.delete(tab.id);
  } else {
    hidden.add(tab.id);
  }
  return {
    ...layout,
    hiddenIds: Array.from(hidden),
  };
}

/**
 * Reorders `activeId` to the position of `overId` across the persisted tab order,
 * preserving hidden tabs, dynamically registered plugin tabs, and saved positions of
 * temporarily unregistered plugin tabs.
 */
export function reorderSidebarLayout(
  registry: NavRegistry,
  layout: SidebarLayout,
  activeId: string,
  overId: string,
): SidebarLayout {
  if (activeId === overId) {
    return layout;
  }

  if (!registry.getTab(activeId) || !registry.getTab(overId)) {
    return layout;
  }

  const seen = new Set<string>();
  const fullOrder: string[] = [];

  for (const id of layout.order) {
    if (!seen.has(id)) {
      seen.add(id);
      fullOrder.push(id);
    }
  }

  for (const tab of registry.resolveAllTabs(layout)) {
    if (!seen.has(tab.id)) {
      seen.add(tab.id);
      fullOrder.push(tab.id);
    }
  }

  const oldIndex = fullOrder.indexOf(activeId);
  const newIndex = fullOrder.indexOf(overId);

  if (oldIndex === -1 || newIndex === -1) {
    return layout;
  }

  const nextOrder = [...fullOrder];
  const [moved] = nextOrder.splice(oldIndex, 1);
  if (moved === undefined) {
    return layout;
  }
  nextOrder.splice(newIndex, 0, moved);

  return {
    ...layout,
    order: nextOrder,
  };
}

export const navRegistry = new NavRegistry();

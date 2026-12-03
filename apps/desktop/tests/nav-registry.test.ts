import { describe, expect, it, vi } from 'vitest';
import {
  CORE_NAV_TABS,
  DEFAULT_TAB_ORDER,
  NavRegistry,
  createDefaultSidebarLayout,
  reorderSidebarLayout,
  toggleTabVisibility,
} from '../src/navigation/NavRegistry';

describe('NavRegistry', () => {
  it('registers all 10 core tabs in default Unsloth-inspired order', () => {
    const registry = new NavRegistry();
    const layout = createDefaultSidebarLayout();
    const tabs = registry.resolveVisibleTabs(layout);

    expect(tabs).toHaveLength(10);
    expect(tabs.map((t) => t.id)).toEqual([
      'models',
      'chats',
      'projects',
      'images',
      'video',
      'translator',
      'rag',
      'agents',
      'kanban',
      'settings',
    ]);
    expect(DEFAULT_TAB_ORDER).toHaveLength(CORE_NAV_TABS.length);
  });

  it('supports dynamic plugin tab registration, subscription, and unregistration', () => {
    const registry = new NavRegistry();
    const listener = vi.fn();
    const unsubscribe = registry.subscribe(listener);

    const unregister = registry.registerPluginTab({
      id: 'training',
      pluginId: 'unsloth-trainer',
      label: 'Training',
    });

    expect(listener).toHaveBeenCalledTimes(1);
    const tabs = registry.resolveVisibleTabs(createDefaultSidebarLayout());
    expect(tabs.map((t) => t.id)).toContain('training');

    unregister();
    expect(listener).toHaveBeenCalledTimes(2);
    expect(registry.resolveVisibleTabs(createDefaultSidebarLayout()).map((t) => t.id)).not.toContain(
      'training',
    );
    unsubscribe();
  });

  it('prevents plugins from overriding core tab ids', () => {
    const registry = new NavRegistry();
    expect(() =>
      registry.registerPluginTab({
        id: 'models',
        pluginId: 'malicious-plugin',
        label: 'Fake Models',
      }),
    ).toThrow(/Cannot override core tab id/);
  });

  it('toggles visibility for hideable tabs, protects settings, and resets to default', () => {
    const registry = new NavRegistry();
    let layout = createDefaultSidebarLayout();

    const videoTab = registry.getTab('video')!;
    const settingsTab = registry.getTab('settings')!;

    layout = toggleTabVisibility(layout, videoTab);
    expect(registry.resolveVisibleTabs(layout).map((t) => t.id)).not.toContain('video');

    // Settings cannot be hidden
    layout = toggleTabVisibility(layout, settingsTab);
    expect(registry.resolveVisibleTabs(layout).map((t) => t.id)).toContain('settings');

    // Reset restores all 10 tabs and default order
    const reset = createDefaultSidebarLayout();
    expect(registry.resolveVisibleTabs(reset).map((t) => t.id)).toEqual(DEFAULT_TAB_ORDER);
  });

  it('stale plugin cleanup does not remove a newer replacement registration', () => {
    const registry = new NavRegistry();
    const unregisterFirst = registry.registerPluginTab({
      id: 'training',
      pluginId: 'trainer-v1',
      label: 'Training v1',
    });
    const unregisterSecond = registry.registerPluginTab({
      id: 'training',
      pluginId: 'trainer-v2',
      label: 'Training v2',
    });

    // Stale cleanup from first registration must not delete the replacement
    unregisterFirst();
    expect(registry.getTab('training')?.customLabel).toBe('Training v2');

    // Cleanup from the current registration removes it
    unregisterSecond();
    expect(registry.getTab('training')).toBeUndefined();
  });

  it('reorders tabs cleanly while preserving hidden tabs and plugin tabs', () => {
    const registry = new NavRegistry();
    registry.registerPluginTab({
      id: 'training',
      pluginId: 'trainer',
      label: 'Training',
    });

    let layout = createDefaultSidebarLayout();
    layout = toggleTabVisibility(layout, registry.getTab('video')!);

    // Move 'kanban' to the top ('models' position)
    const reordered = reorderSidebarLayout(registry, layout, 'kanban', 'models');
    expect(reordered.order[0]).toBe('kanban');
    expect(reordered.order[1]).toBe('models');
    // Hidden tab 'video' and plugin tab 'training' must remain preserved in full order
    expect(reordered.order).toContain('video');
    expect(reordered.order).toContain('training');
    expect(reordered.hiddenIds).toEqual(['video']);

    // Visible tabs reflect the new order while still hiding 'video'
    const visibleIds = registry.resolveVisibleTabs(reordered).map((t) => t.id);
    expect(visibleIds[0]).toBe('kanban');
    expect(visibleIds).not.toContain('video');
    expect(visibleIds).toContain('training');
  });

  it('returns the same layout reference on no-op or unknown tab ids', () => {
    const registry = new NavRegistry();
    const layout = createDefaultSidebarLayout();

    expect(reorderSidebarLayout(registry, layout, 'models', 'models')).toBe(layout);
    expect(reorderSidebarLayout(registry, layout, 'unknown', 'models')).toBe(layout);
    expect(reorderSidebarLayout(registry, layout, 'models', 'unknown')).toBe(layout);
  });

  it('preserves saved position of temporarily unregistered plugin tabs across reorders', () => {
    const registry = new NavRegistry();
    const unregister = registry.registerPluginTab({
      id: 'training',
      pluginId: 'trainer',
      label: 'Training',
    });

    // Save 'training' right at the top (index 0)
    let layout = createDefaultSidebarLayout();
    layout = reorderSidebarLayout(registry, layout, 'training', 'models');
    expect(layout.order[0]).toBe('training');

    // Plugin is temporarily disabled/unregistered
    unregister();

    // User reorders unrelated tabs while plugin is absent
    layout = reorderSidebarLayout(registry, layout, 'kanban', 'chats');
    expect(layout.order[0]).toBe('training');

    // Plugin is registered again — it must reappear at its saved top slot
    registry.registerPluginTab({
      id: 'training',
      pluginId: 'trainer',
      label: 'Training',
    });
    expect(registry.resolveVisibleTabs(layout)[0]?.id).toBe('training');
  });
});

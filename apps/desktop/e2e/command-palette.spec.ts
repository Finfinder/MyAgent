import { expect, test } from '@playwright/test';
import { installTauriMock } from './fixtures/tauriMock';

test.describe('Command Palette (Ctrl+K)', () => {
  test.beforeEach(async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: 'Ustawienia' })).toBeVisible();
  });

  test('opens via Ctrl+K, wires combobox ARIA attributes, filters, and navigates via keyboard', async ({
    page,
  }) => {
    await page.keyboard.press('Control+k');

    const dialog = page.getByRole('dialog', { name: 'Paleta komend' });
    await expect(dialog).toBeVisible();

    const combobox = dialog.getByRole('combobox');
    await expect(combobox).toBeFocused();
    await expect(combobox).toHaveAttribute('aria-expanded', 'true');

    const listboxId = await combobox.getAttribute('aria-controls');
    expect(listboxId).toBeTruthy();

    // Navigate with ArrowDown and confirm aria-activedescendant updates
    const firstActive = await combobox.getAttribute('aria-activedescendant');
    await page.keyboard.press('ArrowDown');
    const secondActive = await combobox.getAttribute('aria-activedescendant');
    expect(secondActive).toBeTruthy();
    expect(secondActive).not.toBe(firstActive);

    // Filter to Kanban and activate with Enter
    await combobox.fill('Kanban');
    const kanbanOption = dialog.getByRole('option', { name: 'Kanban' });
    await expect(kanbanOption).toHaveAttribute('aria-selected', 'true');

    await page.keyboard.press('Enter');
    await expect(dialog).not.toBeVisible();
    await expect(page.getByRole('heading', { level: 1, name: 'Kanban' })).toBeVisible();
  });

  test('toggles theme action and closes cleanly with Escape', async ({ page }) => {
    await expect(page.locator('html')).toHaveClass(/\bdark\b/);

    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Paleta komend' });
    const combobox = dialog.getByRole('combobox');

    await combobox.fill('jasny motyw');
    await expect(dialog.getByRole('option', { name: 'Przełącz na jasny motyw' })).toBeVisible();
    await page.keyboard.press('Enter');

    await expect(dialog).not.toBeVisible();
    await expect(page.locator('html')).not.toHaveClass(/\bdark\b/);

    // Re-open and cancel with Escape
    await page.keyboard.press('Control+k');
    await expect(dialog).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog).not.toBeVisible();
  });
});

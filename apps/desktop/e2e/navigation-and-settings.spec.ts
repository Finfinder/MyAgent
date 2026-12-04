import { expect, test } from '@playwright/test';
import { installTauriMock } from './fixtures/tauriMock';

test.describe('Navigation, i18n, Theme, and Telemetry UI', () => {
  test.beforeEach(async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/');
  });

  test('renders 10 core sidebar tabs and live CPU/RAM/GPU/VRAM telemetry footer', async ({
    page,
  }) => {
    const sidebar = page.getByRole('complementary', { name: 'Przestrzeń robocza' });
    await expect(sidebar).toBeVisible();

    for (const label of [
      'Modele',
      'Chaty',
      'Projekty',
      'Obrazy',
      'Wideo',
      'Tłumacz',
      'RAG',
      'Agenci',
      'Kanban',
      'Ustawienia',
    ]) {
      await expect(sidebar.getByRole('button', { name: label, exact: true })).toBeVisible();
    }

    const telemetryFooter = sidebar.getByRole('region', { name: 'Zasoby sprzętowe' });
    await expect(telemetryFooter).toContainText('25%');
    await expect(telemetryFooter).toContainText('54°C');
    await expect(telemetryFooter).toContainText('16.0 / 64.0 GB');
    await expect(telemetryFooter).toContainText('42%');
    await expect(telemetryFooter).toContainText('62°C');
    await expect(telemetryFooter).toContainText('6.0 / 24.0 GB');

    // Navigate to another tab and back to Settings
    await sidebar.getByRole('button', { name: 'Modele', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Modele' })).toBeVisible();

    await sidebar.getByRole('button', { name: 'Ustawienia', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Ustawienia' })).toBeVisible();
  });

  test('switches UI & AI languages and dark/light theme with persistence across reload', async ({
    page,
  }) => {
    // Default dark theme is applied on <html>
    await expect(page.locator('html')).toHaveClass(/\bdark\b/);

    // Switch theme to Light
    await page.getByRole('button', { name: 'Jasny', exact: true }).click();
    await expect(page.locator('html')).not.toHaveClass(/\bdark\b/);

    // Switch UI language to English and AI language to Polish
    await page.locator('#ui-language-select').selectOption('en');
    await expect(page.getByRole('heading', { level: 1, name: 'Settings' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Models', exact: true })).toBeVisible();

    await page.locator('#ai-language-select').selectOption('pl');

    // Reload page and confirm preferences + theme persisted in mocked backend
    await page.reload();
    await expect(page.getByRole('heading', { level: 1, name: 'Settings' })).toBeVisible();
    await expect(page.locator('#ui-language-select')).toHaveValue('en');
    await expect(page.locator('#ai-language-select')).toHaveValue('pl');
    await expect(page.locator('html')).not.toHaveClass(/\bdark\b/);
  });

  test('hides and restores sidebar tabs and toggles collapsed mode', async ({ page }) => {
    const sidebar = page.getByRole('complementary', { name: 'Przestrzeń robocza' });

    // Hide the "Wideo" tab via Sidebar Preferences Card
    const toggleVideo = page.getByRole('button', { name: 'Przełącz widoczność zakładki Wideo' });
    await expect(toggleVideo).toHaveAttribute('aria-pressed', 'true');
    await toggleVideo.click();
    await expect(toggleVideo).toHaveAttribute('aria-pressed', 'false');
    await expect(sidebar.getByRole('button', { name: 'Wideo', exact: true })).toHaveCount(0);

    // Restore default layout
    await page.getByRole('button', { name: 'Przywróć domyślny układ' }).click();
    await expect(sidebar.getByRole('button', { name: 'Wideo', exact: true })).toBeVisible();

    // Collapse and expand sidebar
    await sidebar.getByRole('button', { name: 'Zwiń menu' }).click();
    await expect(sidebar.getByRole('button', { name: 'Rozwiń menu' })).toBeVisible();
    await sidebar.getByRole('button', { name: 'Rozwiń menu' }).click();
    await expect(sidebar.getByRole('button', { name: 'Zwiń menu' })).toBeVisible();
  });

  test('switches between Settings sections (Hardware & GPU and Diagnostics)', async ({ page }) => {
    await page.getByRole('tab', { name: 'Sprzęt i GPU' }).click();
    await expect(page.getByText('Konfiguracja sprzętu i GPU')).toBeVisible();
    await expect(page.getByText('NVIDIA GeForce RTX 4090', { exact: true })).toBeVisible();
    await expect(page.getByText('HWiNFO64 (Shared Memory)')).toBeVisible();

    await page.getByRole('tab', { name: 'Diagnostyka i Logi' }).click();
    await expect(
      page.getByText('C:\\Users\\Test\\AppData\\Roaming\\MyAgent', { exact: true }),
    ).toBeVisible();
    await expect(
      page.getByText('C:\\Users\\Test\\AppData\\Roaming\\MyAgent\\myagent.db', { exact: true }),
    ).toBeVisible();
    await expect(page.getByText('SPRAWNY (v0.1.0, pid=4242)')).toBeVisible();
  });
});

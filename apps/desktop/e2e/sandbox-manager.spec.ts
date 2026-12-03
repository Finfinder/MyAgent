import { expect, test } from '@playwright/test';
import { installTauriMock } from './fixtures/tauriMock';

test.describe('Sandbox Manager UI (Docker/Podman/WSL2 + Windows AppContainer)', () => {
  test.beforeEach(async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/');
    await page.getByRole('tab', { name: 'Bezpieczeństwo' }).click();
    await expect(
      page.getByRole('heading', { name: 'Menedżer Piaskownicy (Sandbox Manager)' }),
    ).toBeVisible();
  });

  test('displays detected runtimes, persists sandbox limits across reload, and enforces mount policies', async ({
    page,
  }) => {
    // 1. Verify runtime auto-detection probes render (Windows AppContainer zero-config recommended)
    await expect(page.getByTestId('sandbox-probe-windows_native')).toContainText('Dostępne');
    await expect(page.getByTestId('sandbox-probe-docker')).toContainText('Niedostępne');
    await expect(page.getByText('Zalecane: Windows AppContainer + Job Objects')).toBeVisible();

    // 2. Update sandbox limits and network toggle, save, and verify persistence across reload
    await page.locator('#sandbox-backend').selectOption('windows_native');
    await page.locator('#sandbox-memory').fill('256');
    await page.locator('#sandbox-cpu').fill('40');
    await page.locator('#sandbox-timeout').fill('15');
    await page.getByRole('button', { name: 'Zapisz ustawienia piaskownicy' }).click();
    await expect(page.getByText('Zapisano')).toBeVisible();
    await expect(page.getByText('sandbox.config.update')).toBeVisible();

    await page.reload();
    await page.getByRole('tab', { name: 'Bezpieczeństwo' }).click();
    await expect(page.locator('#sandbox-backend')).toHaveValue('windows_native');
    await expect(page.locator('#sandbox-memory')).toHaveValue('256');
    await expect(page.locator('#sandbox-cpu')).toHaveValue('40');

    // 3. Reject mounting an unpermitted host path
    await page.locator('#sandbox-mount-host').fill('C:\\SecretHostDir');
    await page.locator('#sandbox-test-command').fill('echo test');
    await page.getByRole('button', { name: 'Uruchom w piaskownicy' }).click();
    await expect(page.getByText(/Sandbox mount denied/)).toBeVisible();

    // 4. Add an RO folder policy, mount it :ro, and execute successfully inside sandbox
    await page.locator('#fs-policy-path').fill('C:\\Work\\DocsRO');
    await page.locator('#fs-policy-tier').selectOption('ro');
    await page.getByRole('button', { name: 'Dodaj regułę' }).click();
    await expect(page.getByText('C:\\Work\\DocsRO', { exact: true })).toBeVisible();

    await page.locator('#sandbox-mount-host').fill('C:\\Work\\DocsRO');
    await page.locator('#sandbox-mount-mode').selectOption('ro');
    await page.locator('#sandbox-test-command').fill('echo sandbox_ok');
    await page.getByRole('button', { name: 'Uruchom w piaskownicy' }).click();

    const result = page.getByTestId('sandbox-exec-result');
    await expect(result).toContainText('Windows AppContainer + Job Objects');
    await expect(result).toContainText('Kod wyjścia: 0');
    await expect(result).toContainText('sandbox_out: echo sandbox_ok');
    await expect(page.getByText('sandbox.execute')).toBeVisible();
  });
});

import { expect, test } from '@playwright/test';
import { installTauriMock } from './fixtures/tauriMock';

test.describe('Filesystem Policy Guard & Shadow Backup UI', () => {
  test.beforeEach(async ({ page }) => {
    await installTauriMock(page, {
      initialShadowBackups: [
        {
          id: 'bak-1',
          policyId: 'policy-1',
          originalPath: 'C:\\Projects\\MyApp\\README.md',
          backupPath: 'C:\\Users\\Test\\.myagent\\trash-history\\bak-1_README.md.bak',
          sizeBytes: 2048,
          reason: 'pre_write',
          createdAt: '2026-12-03 18:30:00',
          restoredAt: null,
        },
      ],
    });
    await page.goto('/');
    await page.getByRole('tab', { name: 'Bezpieczeństwo' }).click();
    await expect(
      page.getByRole('heading', { name: 'Uprawnienia plików i Shadow Backup' }),
    ).toBeVisible();
  });

  test('adds, updates tier, deletes 3-tier folder policies, and restores a Shadow Backup in one click', async ({
    page,
  }) => {
    // Add an RW-NoDelete folder policy
    await page.locator('#fs-policy-path').fill('C:\\Projects\\MyApp');
    await page.locator('#fs-policy-tier').selectOption('rw_no_delete');
    await page.locator('#fs-policy-label').fill('Repozytorium');
    await page.getByRole('button', { name: 'Dodaj regułę' }).click();

    await expect(page.getByText('C:\\Projects\\MyApp', { exact: true })).toBeVisible();
    await expect(page.getByText('Repozytorium')).toBeVisible();
    await expect(page.getByText('fs.policy.add')).toBeVisible();

    // Change tier inline from RW-NoDelete to RO
    const tierSelect = page.getByLabel('Zmień poziom dostępu dla C:\\Projects\\MyApp');
    await tierSelect.selectOption('ro');
    await expect(tierSelect).toHaveValue('ro');
    await expect(page.getByText('fs.policy.update')).toBeVisible();

    // One-click restore from Shadow Backup
    await expect(page.getByText('C:\\Projects\\MyApp\\README.md', { exact: true })).toBeVisible();
    await page
      .getByRole('button', { name: 'Przywróć kopię pliku C:\\Projects\\MyApp\\README.md' })
      .click();
    await expect(page.getByText('Przywrócono')).toBeVisible();
    await expect(page.getByText('fs.backup.restore')).toBeVisible();

    // Delete folder policy
    await page.getByRole('button', { name: 'Usuń regułę dla C:\\Projects\\MyApp' }).click();
    await expect(page.getByText('C:\\Projects\\MyApp', { exact: true })).toHaveCount(0);
    await expect(page.getByText('fs.policy.delete')).toBeVisible();
  });
});

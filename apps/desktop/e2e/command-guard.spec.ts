import { expect, test } from '@playwright/test';
import { installTauriMock } from './fixtures/tauriMock';

test.describe('Shell AST Command Guard, HITL Queue & NTFS ACL UI', () => {
  test.beforeEach(async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/');
    await page.getByRole('tab', { name: 'Bezpieczeństwo' }).click();
    await expect(
      page.getByRole('heading', { name: 'Strażnik komend AST i kolejka HITL' }),
    ).toBeVisible();
  });

  test('blocks Remove-Item under RW-NoDelete, queues high-risk commands for HITL approval, and toggles NTFS ACL', async ({
    page,
  }) => {
    // 1. Add an RW-NoDelete folder policy and enable optional Windows NTFS DENY Delete
    await page.locator('#fs-policy-path').fill('C:\\Work\\SafeRepo');
    await page.locator('#fs-policy-tier').selectOption('rw_no_delete');
    await page.getByRole('button', { name: 'Dodaj regułę' }).click();
    await expect(page.getByText('C:\\Work\\SafeRepo', { exact: true })).toBeVisible();

    const aclToggle = page.getByRole('button', {
      name: 'Przełącz ochronę NTFS DENY Delete dla C:\\Work\\SafeRepo',
    });
    const deletePolicyButton = page.getByRole('button', {
      name: 'Usuń regułę dla C:\\Work\\SafeRepo',
    });
    await expect(aclToggle).toHaveAttribute('aria-pressed', 'false');
    await aclToggle.click();
    await expect(aclToggle).toHaveAttribute('aria-pressed', 'true');
    await expect(page.getByText('fs.acl.deny_delete_enable')).toBeVisible();
    // Policy deletion MUST stay disabled while NTFS DENY Delete is active
    await expect(deletePolicyButton).toBeDisabled();

    // 2. Submit Remove-Item inside RW-NoDelete -> MUST be blocked immediately
    await page.locator('#cmd-guard-dialect').selectOption('powershell');
    await page.locator('#cmd-guard-cwd').fill('C:\\Work\\SafeRepo');
    await page.locator('#cmd-guard-input').fill('Remove-Item -Force notes.md');
    await page.getByRole('button', { name: 'Oceń i wyślij' }).click();

    const assessment = page.getByTestId('command-guard-assessment');
    await expect(assessment).toContainText('Destrukcyjne (Destructive)');
    await expect(assessment).toContainText('Zablokowane');
    await expect(assessment).toContainText('rw_no_delete_blocks_delete');

    // 3. Submit high-risk network command WITH workingDir -> HITL item displays workingDir
    await page.locator('#cmd-guard-dialect').selectOption('bash');
    await page.locator('#cmd-guard-input').fill('curl https://api.example.com/v1');
    await page.getByRole('button', { name: 'Oceń i wyślij' }).click();

    await expect(assessment).toContainText('Wymaga HITL');
    await expect(page.getByText('Oczekujące HITL: 1')).toBeVisible();
    await expect(page.getByText('Katalog roboczy: C:\\Work\\SafeRepo')).toBeVisible();

    // Submit a second HITL command with NO workingDir -> displays explicit unspecified marker
    await page.locator('#cmd-guard-cwd').fill('');
    await page.locator('#cmd-guard-input').fill('curl https://api.example.com/v2');
    await page.getByRole('button', { name: 'Oceń i wyślij' }).click();
    await expect(page.getByText('Katalog roboczy: (nie określono)')).toBeVisible();

    await page
      .getByRole('button', { name: 'Zatwierdź polecenie curl https://api.example.com/v1' })
      .click();
    await expect(page.getByText('Oczekujące HITL: 1')).toBeVisible();
    await expect(page.getByText('Zatwierdzone')).toBeVisible();
    await expect(page.getByText('command.hitl_approve')).toBeVisible();

    // 4. Switching policy to Full while NTFS ACL is active MUST keep the disable button visible!
    await page
      .getByRole('combobox', { name: 'Zmień poziom dostępu dla C:\\Work\\SafeRepo' })
      .selectOption('full');
    await expect(aclToggle).toBeVisible();
    await expect(aclToggle).toHaveAttribute('aria-pressed', 'true');
    await expect(deletePolicyButton).toBeDisabled();

    // Disabling NTFS ACL on the Full policy removes protection and re-enables policy deletion
    await aclToggle.click();
    await expect(aclToggle).toBeHidden();
    await expect(deletePolicyButton).toBeEnabled();
    await expect(page.getByText('fs.acl.deny_delete_disable')).toBeVisible();
  });
});

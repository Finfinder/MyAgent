import { expect, test } from '@playwright/test';
import { installTauriMock, readMockState } from './fixtures/tauriMock';

test.describe('Encrypted Credential Vault UI', () => {
  test.beforeEach(async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/');
    await page.getByRole('tab', { name: 'Bezpieczeństwo' }).click();
    await expect(page.getByRole('heading', { name: 'Szyfrowany Sejf Poświadczeń' })).toBeVisible();
  });

  test('creates credential preserving whitespace without exposing plaintext in DOM', async ({
    page,
  }) => {
    await page.locator('#vault-entry-type').selectOption('website_login');
    await page.locator('#vault-entry-name').fill('GitHub Work');
    await page.locator('#vault-entry-url').fill('https://github.com');
    await page.locator('#vault-field-username').fill('rafal');
    await page.locator('#vault-field-password').fill('  secret-pass-2026 ');

    await page.getByRole('button', { name: 'Zaszyfruj i zapisz' }).click();

    await expect(page.getByText('GitHub Work')).toBeVisible();
    await expect(page.getByText('vault://entry-1 · https://github.com')).toBeVisible();
    await expect(page.getByText('Wpisy: 1')).toBeVisible();

    // Plaintext secret must never be rendered in the DOM or retained in form inputs
    await expect(page.locator('body')).not.toContainText('secret-pass-2026');
    await expect(page.locator('#vault-field-password')).toHaveValue('');
    await expect(page.locator('#vault-field-username')).toHaveValue('');
    const retainedSecretInInputs = await page.evaluate(() =>
      Array.from(document.querySelectorAll('input, textarea')).some((el) =>
        (el as HTMLInputElement | HTMLTextAreaElement).value.includes('secret-pass-2026'),
      ),
    );
    expect(retainedSecretInInputs).toBe(false);

    // Verify backend received the exact whitespace-sensitive password untouched
    const state = await readMockState(page);
    expect(state.vault.entries).toHaveLength(1);
    expect(state.vault.entries[0].secrets.password).toBe('  secret-pass-2026 ');
  });

  test('enforces master password lock, disables delete while locked, and clears sensitive inputs on lock', async ({
    page,
  }) => {
    // Create one entry first
    await page.locator('#vault-entry-name').fill('OpenAI Key');
    await page.locator('#vault-field-apiKey').fill('sk-test-token-123');
    await page.getByRole('button', { name: 'Zaszyfruj i zapisz' }).click();
    await expect(page.getByText('OpenAI Key')).toBeVisible();

    // Enable Argon2id master password
    await page.getByPlaceholder('Nowe hasło główne (min. 8 znaków)').fill('StrongVault!2026');
    await page.getByRole('button', { name: 'Ustaw hasło główne (Argon2id)' }).click();
    await expect(page.getByText('Hasło główne (Argon2id)', { exact: true })).toBeVisible();

    // Type unsaved sensitive inputs before locking
    await page.locator('#vault-field-apiKey').fill('unsaved-secret-should-clear');
    await page.getByPlaceholder('Obecne hasło główne').fill('StrongVault!2026');
    await page.getByPlaceholder('Nowe hasło główne (min. 8 znaków)').fill('NextPass!2026');

    // Lock vault
    await page.getByRole('button', { name: 'Zablokuj sejf' }).click();
    await expect(page.getByText('Zablokowany', { exact: true })).toBeVisible();

    // Delete button must be disabled while vault is locked
    const deleteBtn = page.getByRole('button', { name: 'Usuń wpis OpenAI Key' });
    await expect(deleteBtn).toBeDisabled();

    // Wrong password fails with error banner
    await page.getByPlaceholder('Wpisz hasło główne...').fill('WrongPass123');
    await page.getByRole('button', { name: 'Odblokuj sejf' }).click();
    await expect(page.getByText(/Authentication failed/i)).toBeVisible();
    await expect(page.getByText('Zablokowany', { exact: true })).toBeVisible();

    // Correct password unlocks and previously unsaved secret/password inputs were cleared
    await page.getByPlaceholder('Wpisz hasło główne...').fill('StrongVault!2026');
    await page.getByRole('button', { name: 'Odblokuj sejf' }).click();
    await expect(page.getByText('Odblokowany')).toBeVisible();
    await expect(page.locator('#vault-field-apiKey')).toHaveValue('');
    await expect(page.getByPlaceholder('Obecne hasło główne')).toHaveValue('');
    await expect(page.getByPlaceholder('Nowe hasło główne (min. 8 znaków)')).toHaveValue('');

    // Delete now works once unlocked
    await expect(deleteBtn).toBeEnabled();
    await deleteBtn.click();
    await expect(page.getByText('Brak zapisanych poświadczeń w sejfie.')).toBeVisible();

    // Disable master password and enable Windows Hello
    await page.getByPlaceholder('Obecne hasło główne').fill('StrongVault!2026');
    await page.getByRole('button', { name: 'Wyłącz hasło główne' }).click();
    await expect(page.getByText('Sejf systemu OS (DPAPI / Keychain)')).toBeVisible();

    await page.getByRole('button', { name: 'Włącz Windows Hello' }).click();
    await expect(page.getByText('Windows Hello + DPAPI')).toBeVisible();
  });

  test('redacts stored vault secrets and provider keys via Secret Scrubber and records immutable audit logs', async ({
    page,
  }) => {
    await expect(
      page.getByRole('heading', { name: 'Polityka Zero-Secret i Secret Scrubber' }),
    ).toBeVisible();

    // Save a secret in the vault
    await page.locator('#vault-entry-name').fill('Anthropic Prod');
    await page.locator('#vault-field-apiKey').fill('my-vault-prod-secret-7788');
    await page.getByRole('button', { name: 'Zaszyfruj i zapisz' }).click();
    await expect(page.getByText('vault.create')).toBeVisible();

    // Run live Secret Scrubber test with both stored vault secret, provider key, and safe handle
    const sample =
      'handle=vault://entry-1 leaked=my-vault-prod-secret-7788 openai=sk-proj-1234567890ABCDEFGHIJKLMN';
    await page.locator('#scrubber-test-input').fill(sample);
    await page.getByRole('button', { name: 'Sprawdź redakcję' }).click();

    const preview = page.getByTestId('scrubber-preview-output');
    await expect(preview).toContainText('handle=vault://entry-1');
    await expect(preview).toContainText('[REDACTED:vault://entry-1]');
    await expect(preview).toContainText('[REDACTED:openai_key]');
    await expect(preview).not.toContainText('my-vault-prod-secret-7788');
    await expect(preview).not.toContainText('sk-proj-1234567890');

    // Input must clear after scrubbing and audit log must record scrubber.redact without plaintext
    await expect(page.locator('#scrubber-test-input')).toHaveValue('');
    await expect(page.getByText('scrubber.redact')).toBeVisible();
    await expect(page.locator('body')).not.toContainText('my-vault-prod-secret-7788');
  });
});

import { expect, test } from '@playwright/test';
import { installTauriMock } from './fixtures/tauriMock';

test.describe('Models Tab & Settings — llama-server Binary Manager & Multi-Slot Supervisor UI', () => {
  test.beforeEach(async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/');
  });

  test('downloads verified binary in Settings -> Hardware & GPU, then creates & runs concurrent Chat + Embedding slots in Models tab', async ({
    page,
  }) => {
    // 1. Open Settings -> Hardware & GPU and install hardware-matched CUDA binary
    await page.getByRole('tab', { name: 'Sprzęt i GPU' }).click();
    await expect(
      page.getByRole('heading', { name: 'Menedżer binariów llama-server' }),
    ).toBeVisible();
    await expect(page.getByText('Zalecany backend: NVIDIA CUDA')).toBeVisible();
    await page.getByRole('button', { name: 'Sprawdź aktualizacje' }).click();
    await expect(page.getByText('Dostępna aktualizacja: b5120')).toBeVisible();

    await page.getByRole('button', { name: 'Pobierz i zweryfikuj' }).click();
    await expect(page.getByTestId('llama-binary-installed-badge')).toContainText(
      'Zainstalowano b5120 (SHA-256 OK)',
    );
    const progressCard = page.getByTestId('llama-install-progress');
    await expect(progressCard).toBeVisible();
    await expect(progressCard).toContainText('100%');
    await expect(progressCard.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '100');

    // Switch to Models tab (confirm binary manager is no longer rendered there)
    const sidebar = page.getByRole('complementary', { name: 'Przestrzeń robocza' });
    await sidebar.getByRole('button', { name: 'Modele', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Modele' })).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Menedżer binariów llama-server' })).toHaveCount(
      0,
    );

    // 2. Create primary Chat LLM slot with custom ctx-size, flash-attn, KV-cache, coding preset & chat-template
    await page.locator('#llama-cfg-name').fill('Qwen2.5-Coder-7B');
    await page.locator('#llama-cfg-role').selectOption('chat');
    await page.locator('#llama-cfg-path').fill('C:\\Models\\qwen2.5-coder-7b-q4_k_m.gguf');
    await page.locator('#llama-cfg-ctx').fill('16384');
    await page.locator('#llama-cfg-fa').selectOption('on');
    await page.locator('#llama-cfg-kv-v').selectOption('q4_0');
    await page.locator('#llama-cfg-preset').selectOption('coding');
    await expect(page.locator('#llama-cfg-temp')).toHaveValue('0.15');
    await page
      .locator('#llama-cfg-template')
      .fill('{% for m in messages %}{{ m.content }}{% endfor %}');
    await page.getByRole('button', { name: 'Zapisz konfigurację slotu' }).click();

    // 3. Create second concurrent Embedding slot (BGE-M3)
    await page.locator('#llama-cfg-name').fill('BGE-M3 Embedding');
    await page.locator('#llama-cfg-role').selectOption('embedding');
    await page.locator('#llama-cfg-path').fill('C:\\Models\\bge-m3-f16.gguf');
    await page.locator('#llama-cfg-ctx').fill('4096');
    await page.getByRole('button', { name: 'Zapisz konfigurację slotu' }).click();

    const chatSlot = page.getByTestId('llama-slot-slot-1');
    const embedSlot = page.getByTestId('llama-slot-slot-2');
    await expect(chatSlot).toContainText('Qwen2.5-Coder-7B');
    await expect(embedSlot).toContainText('BGE-M3 Embedding');

    // 4. Start BOTH concurrent slots and inspect live tok/s, KV-cache, VRAM, and server logs
    await chatSlot.getByRole('button', { name: 'Uruchom' }).click();
    await embedSlot.getByRole('button', { name: 'Uruchom' }).click();

    await expect(chatSlot).toContainText('Działa');
    await expect(embedSlot).toContainText('Działa');
    await expect(chatSlot).toContainText('Generowanie: 58.4 tok/s');
    await expect(chatSlot).toContainText('KV-Cache: 25.0%');
    await expect(chatSlot).toContainText('VRAM: 6144 / 24576 MB');

    await chatSlot.getByRole('button', { name: /Logi serwera/ }).click();
    await expect(page.getByTestId('llama-slot-logs-slot-1')).toContainText(
      'loaded Qwen2.5-Coder-7B (chat)',
    );

    // 5. Stop all concurrent slots cleanly
    await page.getByRole('button', { name: 'Zatrzymaj wszystkie' }).click();
    await expect(chatSlot).toContainText('Zatrzymany');
    await expect(embedSlot).toContainText('Zatrzymany');
  });
});

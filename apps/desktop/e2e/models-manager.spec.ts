import { expect, test } from '@playwright/test';
import { installTauriMock } from './fixtures/tauriMock';

test.describe('Models Hub, HF Downloader, Run Settings & llama-server Supervisor UI', () => {
  test.beforeEach(async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/');
  });

  test('configures HF token & llama-server binary in Settings, filters & downloads HF GGUF models, configures Run Settings, and auto-navigates on Load model', async ({
    page,
  }) => {
    // 1. Settings -> Hardware & GPU: verify backend dropdowns ONLY show hardware-supported backends (CUDA, Vulkan, CPU — NO ROCm / Metal)
    await page.getByRole('tab', { name: 'Sprzęt i GPU' }).click();
    await expect(
      page.getByRole('heading', { name: 'Menedżer binariów llama-server' }),
    ).toBeVisible();
    const hwBackendSelect = page.locator('#compute-backend-select');
    await expect(hwBackendSelect.locator('option[value="cuda"]')).toHaveCount(1);
    await expect(hwBackendSelect.locator('option[value="vulkan"]')).toHaveCount(1);
    await expect(hwBackendSelect.locator('option[value="cpu"]')).toHaveCount(1);
    await expect(hwBackendSelect.locator('option[value="rocm"]')).toHaveCount(0);
    await expect(hwBackendSelect.locator('option[value="metal"]')).toHaveCount(0);

    const binBackendSelect = page.locator('#llama-binary-backend');
    await expect(binBackendSelect.locator('option[value="cuda"]')).toHaveCount(1);
    await expect(binBackendSelect.locator('option[value="rocm"]')).toHaveCount(0);
    await expect(binBackendSelect.locator('option[value="metal"]')).toHaveCount(0);
    await page.getByRole('button', { name: 'Sprawdź aktualizacje' }).click();
    await expect(page.getByText('Dostępna aktualizacja: b5120')).toBeVisible();
    await page.getByRole('button', { name: 'Pobierz i zweryfikuj' }).click();
    await expect(page.getByTestId('llama-binary-installed-badge')).toContainText(
      'Zainstalowano b5120 (SHA-256 OK)',
    );

    const hfCard = page.getByTestId('hf-settings-card');
    await expect(hfCard).toBeVisible();
    await hfCard.getByTestId('hf-token-input').fill('hf_e2e_secret_token_987654');
    await hfCard.getByTestId('hf-token-save-btn').click();
    await expect(hfCard).toContainText('Token zapisany (hf_e2••••••••)');
    await hfCard.getByTestId('hf-token-verify-btn').click();
    await expect(hfCard).toContainText('Połączono jako @rafal_dev');
    await hfCard.getByTestId('hf-change-models-dir-btn').click();
    await expect(hfCard.getByTestId('hf-models-dir-path')).toHaveText('D:\\AI\\Models');

    // 2. Switch to Models tab — Always Split View Hub with Discover & On Device
    const sidebar = page.getByRole('complementary', { name: 'Przestrzeń robocza' });
    await sidebar.getByRole('button', { name: 'Modele', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Modele' })).toBeVisible();
    await expect(page.getByTestId('model-hub-panel')).toBeVisible();
    await expect(page.getByTestId('discover-item-Qwen4-35B-A3B-GGUF')).toBeVisible();

    // Verify transport selector (Auto / HTTP / Xet) works
    await page.getByTestId('transport-xet').click();
    await expect(page.getByTestId('transport-xet')).toHaveAttribute('aria-pressed', 'true');

    // 3. Dynamic Format dropdown: MUST show GGUF and MUST NOT show MLX on Windows/CUDA
    await page.getByTestId('hub-format-btn').click();
    const formatMenu = page.getByTestId('hub-format-menu');
    await expect(formatMenu.getByTestId('format-option-all')).toBeVisible();
    await expect(formatMenu.getByTestId('format-option-recommended')).toBeVisible();
    await expect(formatMenu.getByTestId('format-option-gguf')).toBeVisible();
    await expect(formatMenu.getByTestId('format-option-mlx')).toHaveCount(0);
    await page.getByTestId('hub-format-btn').click();

    // 4. Filters popover: Capabilities + Parameters + Context, NO Uploader & NO Datasets only
    await page.getByTestId('hub-filters-btn').click();
    const filtersPopover = page.getByTestId('model-filters-popover');
    await expect(filtersPopover).toBeVisible();
    await expect(filtersPopover).not.toContainText('Uploader');
    await expect(filtersPopover).not.toContainText('Datasets only');
    // Vision filter MUST show multimodal Qwen4 and MUST hide text-only Llama-3.3-8B-Text-GGUF
    await filtersPopover.getByTestId('filter-cap-vision').click();
    await expect(page.getByTestId('discover-item-Qwen4-35B-A3B-GGUF')).toBeVisible();
    await expect(page.getByTestId('discover-item-Llama-3.3-8B-Text-GGUF')).toHaveCount(0);
    // Switching to Text only MUST show Llama-3.3-8B-Text-GGUF and hide Vision Qwen4
    await filtersPopover.getByTestId('filter-cap-vision').click();
    await filtersPopover.getByTestId('filter-cap-text').click();
    await expect(page.getByTestId('discover-item-Llama-3.3-8B-Text-GGUF')).toBeVisible();
    await expect(page.getByTestId('discover-item-Qwen4-35B-A3B-GGUF')).toHaveCount(0);
    // Image gen filter
    await filtersPopover.getByTestId('filter-cap-text').click();
    await filtersPopover.getByTestId('filter-cap-image_gen').click();
    await expect(page.getByTestId('discover-item-MiniMax-H3-Image-GGUF')).toBeVisible();
    await expect(page.getByTestId('discover-item-Qwen4-35B-A3B-GGUF')).toHaveCount(0);
    await filtersPopover.getByTestId('filters-reset-btn').click();
    await expect(page.getByTestId('discover-item-Qwen4-35B-A3B-GGUF')).toBeVisible();
    await page.getByTestId('hub-filters-btn').click();

    // 5. Inspect quantizations & VRAM fit, verify ArrowDown/ArrowUp keyboard selection, then Download Qwen4
    await page.getByTestId('discover-item-Qwen4-35B-A3B-GGUF').click();
    await expect(page.getByTestId('detail-repo-name')).toHaveText('Qwen4-35B-A3B-GGUF');
    await page.keyboard.press('ArrowDown');
    await expect(page.getByTestId('detail-repo-name')).toHaveText('Llama-3.3-8B-Text-GGUF');
    await expect(page.getByTestId('discover-item-Llama-3.3-8B-Text-GGUF')).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(page.getByTestId('detail-repo-name')).toHaveText('Qwen4-35B-A3B-GGUF');
    await expect(page.getByTestId('discover-item-Qwen4-35B-A3B-GGUF')).toBeFocused();
    await page.getByTestId('quant-selector-btn').click();
    const quantMenu = page.getByTestId('quant-dropdown-menu');
    await expect(quantMenu.getByTestId('quant-option-UD-Q4_K_M')).toContainText(
      'Zmieści się w VRAM',
    );
    await expect(quantMenu.getByTestId('quant-option-Q8_0')).toContainText(
      'Częściowy offload GPU+RAM',
    );
    await quantMenu.getByTestId('quant-option-UD-Q4_K_M').click();

    // Downloads panel MUST be hidden when no downloads are active
    await expect(page.getByTestId('model-downloads-panel')).toHaveCount(0);

    // Start concurrent downloads of TWO models (Qwen4 + MiniMax Image) to verify:
    // - dedicated Downloads Panel appears between Hub & Slots with overall progress
    // - jumping to a downloading model from the panel works
    // - panel hides automatically on completion & floating toast notifies user
    await page.getByTestId('detail-download-btn').click();
    const downloadsPanel = page.getByTestId('model-downloads-panel');
    await expect(downloadsPanel).toBeVisible();
    await expect(downloadsPanel.getByTestId('downloads-active-count')).toContainText('1 w toku');
    await expect(downloadsPanel.getByTestId('download-item-Qwen4-35B-A3B-GGUF')).toBeVisible();

    // Switch to MiniMax Image model while Qwen4 is downloading & start a second concurrent download
    await page.getByTestId('discover-item-MiniMax-H3-Image-GGUF').click();
    await page.getByTestId('detail-download-btn').click();
    await expect(downloadsPanel.getByTestId('downloads-active-count')).toContainText('2 w toku');
    await expect(downloadsPanel.getByTestId('downloads-overall-progress')).toBeVisible();
    await expect(downloadsPanel.getByTestId('download-item-MiniMax-H3-Image-GGUF')).toBeVisible();

    // Jump back to Qwen4 directly from the Downloads Panel
    await downloadsPanel.getByTestId('download-jump-Qwen4-35B-A3B-GGUF').click();
    await expect(page.getByTestId('detail-repo-name')).toHaveText('Qwen4-35B-A3B-GGUF');

    // Wait for both downloads to finish -> panel disappears, completion toast appears, Run button ready
    await expect(page.getByTestId('model-downloads-panel')).toHaveCount(0, { timeout: 5000 });
    const toastContainer = page.getByTestId('download-toast-container');
    await expect(toastContainer).toBeVisible();
    await expect(toastContainer).toContainText('Model gotowy do użycia');
    await expect(toastContainer).toContainText('został pobrany i jest gotowy do użycia.');
    await expect(page.getByTestId('detail-run-btn')).toBeVisible();

    // 6. Switch to On Device tab: Pin/Unpin, Reveal in Explorer menu
    await page.getByTestId('hub-tab-on-device').click();
    await expect(page.getByTestId('on-device-item-Qwen4-35B-A3B-GGUF')).toBeVisible();
    await page.getByTestId('local-row-menu-Qwen4-35B-A3B-GGUF').click();
    const rowMenu = page.getByTestId('local-row-dropdown-Qwen4-35B-A3B-GGUF');
    await expect(rowMenu).toContainText('Pokaż w Eksploratorze');
    await expect(rowMenu).toContainText('Usuń');
    await rowMenu.getByRole('button', { name: 'Przypnij' }).click();
    await expect(page.getByText('PRZYPIĘTE')).toBeVisible();

    // 7. Click Run on Qwen4 -> Run Settings Modal (Basic + Advanced + Live VRAM) -> Load model -> Auto-navigates to Chats!
    await page
      .getByTestId('on-device-item-Qwen4-35B-A3B-GGUF')
      .getByRole('button', { name: /Qwen4-35B-A3B-GGUF/ })
      .click();
    await page.getByTestId('detail-run-btn').click();

    const modal = page.getByTestId('run-settings-modal');
    await expect(modal).toBeVisible();
    await expect(modal).not.toContainText('BETA');
    await expect(modal.getByTestId('est-gpu-memory')).toContainText('GiB');

    // Verify Target Tab combo ONLY offers compatible options (Chaty, Agenci, Pozostań w Modele — NO Obrazy/Wideo)
    const targetTabSelect = modal.getByTestId('run-target-tab-select');
    await expect(targetTabSelect).toHaveValue('chats');
    await expect(targetTabSelect.locator('option')).toHaveCount(3);
    await expect(targetTabSelect.locator('option[value="chats"]')).toHaveCount(1);
    await expect(targetTabSelect.locator('option[value="agents"]')).toHaveCount(1);
    await expect(targetTabSelect.locator('option[value="models"]')).toHaveCount(1);
    await expect(targetTabSelect.locator('option[value="video"]')).toHaveCount(0);
    await expect(targetTabSelect.locator('option[value="images"]')).toHaveCount(0);

    // Multi-select Assigned Modules: toggle BOTH Chaty & Agenci on!
    await expect(modal.getByTestId('run-module-chats')).toHaveAttribute('aria-pressed', 'true');
    await modal.getByTestId('run-module-agents').click();
    await expect(modal.getByTestId('run-module-agents')).toHaveAttribute('aria-pressed', 'true');
    await expect(modal.getByTestId('run-module-video')).toHaveCount(0);

    // Backend dropdown in Run Settings MUST exclude ROCm & Metal on Windows + NVIDIA
    const runBackendSelect = modal.getByTestId('run-backend-select');
    await expect(runBackendSelect.locator('option[value="auto"]')).toHaveCount(1);
    await expect(runBackendSelect.locator('option[value="cuda"]')).toHaveCount(1);
    await expect(runBackendSelect.locator('option[value="vulkan"]')).toHaveCount(1);
    await expect(runBackendSelect.locator('option[value="cpu"]')).toHaveCount(1);
    await expect(runBackendSelect.locator('option[value="rocm"]')).toHaveCount(0);
    await expect(runBackendSelect.locator('option[value="metal"]')).toHaveCount(0);

    // Toggle Advanced settings and verify MEMORY / SPEED / OUTPUT / SERVER sections appear
    await expect(modal.getByTestId('run-advanced-sections')).toHaveCount(0);
    await modal.getByTestId('run-advanced-toggle').click();
    const adv = modal.getByTestId('run-advanced-sections');
    await expect(adv).toBeVisible();
    await expect(adv).toContainText('PAMIĘĆ');
    await expect(adv).toContainText('SZYBKOŚĆ');
    await expect(adv).toContainText('WYJŚCIE');
    await expect(adv).toContainText('SERWER');

    // Load model -> launches llama-server slot and auto-switches to Chats tab!
    await modal.getByTestId('run-load-model-btn').click();
    await expect(page.getByRole('heading', { level: 1, name: 'Chaty' })).toBeVisible();

    // 8. Return to Models -> verify active running slot below Model Hub, then load Image model -> auto-switches to Images tab!
    await sidebar.getByRole('button', { name: 'Modele', exact: true }).click();
    const slotsPanel = page.getByTestId('llama-slots-panel');
    await expect(slotsPanel).toContainText('Qwen4-35B-A3B-GGUF');
    await expect(slotsPanel).toContainText('Chaty');
    await expect(slotsPanel).toContainText('Agenci');
    await expect(slotsPanel).toContainText('Działa');
    await expect(slotsPanel).toContainText('Generowanie: 58.4 tok/s');

    await page.getByTestId('hub-tab-on-device').click();
    await page
      .getByTestId('on-device-item-MiniMax-H3-Image-GGUF')
      .getByRole('button', { name: /MiniMax-H3-Image-GGUF/ })
      .click();
    await page.getByTestId('detail-run-btn').click();
    const imageModal = page.getByTestId('run-settings-modal');
    const imageTabSelect = imageModal.getByTestId('run-target-tab-select');
    await expect(imageTabSelect).toHaveValue('images');
    await expect(imageTabSelect.locator('option')).toHaveCount(2);
    await expect(imageTabSelect.locator('option[value="images"]')).toHaveCount(1);
    await expect(imageTabSelect.locator('option[value="models"]')).toHaveCount(1);
    await expect(imageTabSelect.locator('option[value="chats"]')).toHaveCount(0);
    await imageModal.getByTestId('run-load-model-btn').click();
    await expect(page.getByRole('heading', { level: 1, name: 'Obrazy' })).toBeVisible();
  });
});

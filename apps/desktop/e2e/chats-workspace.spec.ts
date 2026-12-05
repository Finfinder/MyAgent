import { expect, test } from '@playwright/test';
import { installTauriMock } from './fixtures/tauriMock';

test.describe('Multi-threaded Chats, Branching, Split View Arena, <think>, KaTeX, Mermaid & Attachments (#16)', () => {
  test.beforeEach(async ({ page }) => {
    await installTauriMock(page);
    await page.goto('/');
  });

  test('supports folders, pinning, FTS5 search, Markdown/KaTeX/Mermaid/<think>/tool-call rendering, non-destructive branching, Split View Arena, attachments, and MD/JSON export', async ({
    page,
  }) => {
    const sidebar = page.getByRole('complementary', { name: 'Przestrzeń robocza' });
    await sidebar.getByRole('button', { name: 'Chaty', exact: true }).click();
    await expect(page.getByTestId('chats-workspace')).toBeVisible();

    // 1. Create folder & start a new chat inside it
    await page.getByTestId('new-folder-btn').click();
    await page.getByTestId('new-folder-input').fill('Architektura');
    await page.getByTestId('create-folder-confirm-btn').click();
    await expect(page.getByTestId('chat-folder-Architektura')).toBeVisible();
    await page.getByTestId('chat-folder-Architektura').click();
    await page.getByTestId('new-chat-btn').click();

    // 2. Attach Image (VLM) + Code (.rs) + PDF via native picker & send first message
    await page.getByTestId('chat-attach-btn').click();
    await expect(page.getByTestId('pending-attachment-arch-diagram.png')).toBeVisible();
    await expect(page.getByTestId('pending-attachment-main.rs')).toBeVisible();
    await expect(page.getByTestId('pending-attachment-spec.pdf')).toBeVisible();

    await page.getByTestId('chat-input').fill('Wyjaśnij zażółć gęślą jaźń i pokaż diagram');
    await page.getByTestId('chat-send-btn').click();

    // 3. Verify rich message rendering: attachments, collapsible <think>, tool-call card, code block, KaTeX, Mermaid
    await expect(page.getByTestId('message-attachment-arch-diagram.png')).toBeVisible();
    await expect(page.getByTestId('message-attachment-main.rs')).toBeVisible();
    await expect(page.getByTestId('message-attachment-spec.pdf')).toBeVisible();

    const thinkBlock = page.getByTestId('thinking-block');
    await expect(thinkBlock).toBeVisible();
    await thinkBlock.getByTestId('thinking-block-toggle').click();
    await expect(thinkBlock.getByTestId('thinking-block-body')).toContainText('Sprawdzam kontekst');

    const toolCard = page.getByTestId('tool-call-card-read_file');
    await expect(toolCard).toBeVisible();
    await toolCard.getByTestId('tool-call-toggle-read_file').click();
    await expect(toolCard).toContainText('Cargo.toml');
    await expect(toolCard).toContainText('myagent-desktop');

    await expect(page.getByTestId('code-block')).toContainText('Hello MyAgent');
    await expect(page.getByTestId('katex-block')).toBeVisible();
    await expect(page.getByTestId('katex-block').locator('.katex')).toHaveCount(1);
    await expect(page.getByTestId('mermaid-diagram')).toBeVisible();

    // 4. Non-destructive Branching: edit earlier user message -> creates branch 2 / 2 without losing branch 1 / 2
    await page.getByTestId('edit-message-btn').click();
    await page.getByTestId('edit-message-textarea').fill('Zedytowana gałąź numer dwa');
    await page.getByTestId('save-edit-branch-btn').click();

    await expect(page.getByTestId('branch-switcher-user')).toBeVisible();
    await expect(page.getByTestId('branch-counter')).toHaveText('2 / 2');
    await expect(page.getByTestId('chat-message-list')).toContainText('Zedytowana gałąź numer dwa');

    // Switch back to Branch 1 / 2 and confirm original history is untouched!
    await page.getByTestId('branch-prev-btn').click();
    await expect(page.getByTestId('branch-counter')).toHaveText('1 / 2');
    await expect(page.getByTestId('chat-message-list')).toContainText('Wyjaśnij zażółć gęślą jaźń');

    // 5. Regenerate assistant response non-destructively (creates assistant branch 2 / 2)
    await page.getByTestId('regenerate-btn-primary').click();
    await expect(page.getByTestId('branch-switcher-assistant')).toContainText('2 / 2');
    await expect(page.getByTestId('chat-message-list')).toContainText(
      'Wygenerowana ponownie odpowiedź v2',
    );

    // 6. Pin conversation & verify FTS5 search finds diacritic-normalized text
    const convMenuBtn = page.locator('[data-testid^="chat-conv-menu-"]').first();
    await convMenuBtn.click();
    await page.locator('[data-testid^="chat-pin-btn-"]').first().click();
    await expect(page.getByTestId('chat-pinned-section')).toBeVisible();

    await page.getByTestId('chat-search-input').fill('zazolc');
    await expect(page.getByTestId('chat-search-results')).toContainText(
      'Wyjaśnij zażółć gęślą jaźń',
    );
    await page.getByTestId('chat-search-input').fill('');

    // 7. Export to Markdown & JSON
    await page.getByTestId('chat-export-btn').click();
    await page.getByTestId('chat-export-md').click();
    await expect(page.getByTestId('chat-export-notice')).toContainText('.md');

    await page.getByTestId('chat-export-btn').click();
    await page.getByTestId('chat-export-json').click();
    await expect(page.getByTestId('chat-export-notice')).toContainText('.json');

    // 8. Two-model Split View (Arena) comparison + Sandbox/System toggle
    await page.getByTestId('chat-mode-system').click();
    await expect(page.getByTestId('chat-mode-system')).toHaveAttribute('aria-pressed', 'true');

    await page.getByTestId('new-chat-btn').click();
    await page.getByTestId('chat-split-view-toggle').click();
    await expect(page.getByTestId('chat-split-view-toggle')).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await expect(page.getByTestId('chat-secondary-model-select')).toBeVisible();

    await page.getByTestId('chat-input').fill('Porównaj Rust i TypeScript');
    await page.getByTestId('chat-send-btn').click();

    const arenaRow = page.getByTestId('arena-split-row');
    await expect(arenaRow).toBeVisible();
    await expect(arenaRow.getByTestId('arena-card-primary')).toContainText('Qwen4-35B-A3B-GGUF');
    await expect(arenaRow.getByTestId('arena-card-secondary')).toContainText(
      'Llama-3.3-8B-Text-GGUF',
    );
    await arenaRow.getByTestId('arena-pick-secondary').click();
    await expect(arenaRow.getByTestId('arena-pick-secondary')).toContainText('Wybrana gałąź');
  });
});

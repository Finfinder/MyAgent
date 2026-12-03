import js from '@eslint/js';
import tseslint from 'typescript-eslint';
import i18next from 'eslint-plugin-i18next';

export default tseslint.config(
  {
    ignores: ['**/dist/**', '**/target/**', '**/node_modules/**', 'apps/desktop/src-tauri/gen/**'],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ['apps/desktop/src/**/*.{ts,tsx}'],
    plugins: {
      i18next,
    },
    rules: {
      // Phase 0: Warn on literal UI strings; will be switched to 'error' in Phase 1 once i18next is wired.
      'i18next/no-literal-string': ['warn', { markupOnly: true }],
    },
  },
);

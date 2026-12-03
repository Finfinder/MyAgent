import 'i18next';
import type commonEn from './locales/en/common.json';
import type settingsEn from './locales/en/settings.json';
import type errorsEn from './locales/en/errors.json';

declare module 'i18next' {
  interface CustomTypeOptions {
    defaultNS: 'common';
    resources: {
      common: typeof commonEn;
      settings: typeof settingsEn;
      errors: typeof errorsEn;
    };
  }
}

import 'i18next';
import type commonEn from './locales/en/common.json';
import type settingsEn from './locales/en/settings.json';
import type errorsEn from './locales/en/errors.json';
import type navEn from './locales/en/nav.json';
import type modelsEn from './locales/en/models.json';
import type chatsEn from './locales/en/chats.json';

declare module 'i18next' {
  interface CustomTypeOptions {
    defaultNS: 'common';
    resources: {
      common: typeof commonEn;
      settings: typeof settingsEn;
      errors: typeof errorsEn;
      nav: typeof navEn;
      models: typeof modelsEn;
      chats: typeof chatsEn;
    };
  }
}

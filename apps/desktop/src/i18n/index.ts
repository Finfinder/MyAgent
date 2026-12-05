import i18next, { type i18n as I18nInstance } from 'i18next';
import { initReactI18next } from 'react-i18next';
import type { SupportedLanguage } from '@myagent/shared';

import commonPl from './locales/pl/common.json';
import settingsPl from './locales/pl/settings.json';
import errorsPl from './locales/pl/errors.json';
import navPl from './locales/pl/nav.json';
import modelsPl from './locales/pl/models.json';
import chatsPl from './locales/pl/chats.json';

import commonEn from './locales/en/common.json';
import settingsEn from './locales/en/settings.json';
import errorsEn from './locales/en/errors.json';
import navEn from './locales/en/nav.json';
import modelsEn from './locales/en/models.json';
import chatsEn from './locales/en/chats.json';

export const resources = {
  pl: {
    common: commonPl,
    settings: settingsPl,
    errors: errorsPl,
    nav: navPl,
    models: modelsPl,
    chats: chatsPl,
  },
  en: {
    common: commonEn,
    settings: settingsEn,
    errors: errorsEn,
    nav: navEn,
    models: modelsEn,
    chats: chatsEn,
  },
} as const;

export const defaultNS = 'common' as const;
export const supportedLanguages: readonly SupportedLanguage[] = ['pl', 'en'] as const;

/**
 * Initializes and returns a configured i18next instance with PL & EN namespaces.
 */
export function initI18n(initialLanguage: SupportedLanguage = 'pl'): I18nInstance {
  if (!i18next.isInitialized) {
    void i18next.use(initReactI18next).init({
      resources,
      lng: initialLanguage,
      fallbackLng: 'en',
      supportedLngs: [...supportedLanguages],
      defaultNS,
      ns: ['common', 'settings', 'errors', 'nav', 'models', 'chats'],
      interpolation: {
        escapeValue: false,
      },
      returnNull: false,
    });
  }
  return i18next;
}

/**
 * Changes the active UI language immediately without reloading the window.
 */
export async function setUiLanguage(language: SupportedLanguage): Promise<void> {
  await i18next.changeLanguage(language);
  if (typeof document !== 'undefined') {
    document.documentElement.lang = language;
  }
}

export const i18n = initI18n('pl');

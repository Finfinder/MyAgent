import { describe, expect, it } from 'vitest';
import { LanguagePreferencesSchema } from '@myagent/shared';
import { i18n, resources, setUiLanguage } from '../src/i18n';

function collectLeafKeys(obj: Record<string, unknown>, prefix = ''): string[] {
  const keys: string[] = [];
  for (const [k, v] of Object.entries(obj)) {
    const full = prefix ? `${prefix}.${k}` : k;
    if (v !== null && typeof v === 'object' && !Array.isArray(v)) {
      keys.push(...collectLeafKeys(v as Record<string, unknown>, full));
    } else {
      keys.push(full);
    }
  }
  return keys.sort();
}

function normalizePluralBase(keys: string[]): string[] {
  return Array.from(new Set(keys.map((k) => k.replace(/_(one|few|many|other)$/, '')))).sort();
}

describe('i18next PL/EN setup', () => {
  it('has 100% namespace and base-key parity between PL and EN', () => {
    const plNamespaces = Object.keys(resources.pl).sort();
    const enNamespaces = Object.keys(resources.en).sort();
    expect(plNamespaces).toEqual(enNamespaces);

    for (const ns of enNamespaces as Array<keyof typeof resources.en>) {
      const plKeys = normalizePluralBase(
        collectLeafKeys(resources.pl[ns] as Record<string, unknown>),
      );
      const enKeys = normalizePluralBase(
        collectLeafKeys(resources.en[ns] as Record<string, unknown>),
      );
      expect(plKeys).toEqual(enKeys);
    }
  });

  it('handles Polish pluralization (_one, _few, _many) accurately', async () => {
    await setUiLanguage('pl');
    expect(i18n.t('common:plurals.models', { count: 1 })).toBe('1 model');
    expect(i18n.t('common:plurals.models', { count: 2 })).toBe('2 modele');
    expect(i18n.t('common:plurals.models', { count: 5 })).toBe('5 modeli');
    expect(i18n.t('common:plurals.models', { count: 22 })).toBe('22 modele');
    expect(i18n.t('common:plurals.models', { count: 25 })).toBe('25 modeli');

    expect(i18n.t('common:plurals.tabs', { count: 1 })).toBe('1 zakładka');
    expect(i18n.t('common:plurals.tabs', { count: 3 })).toBe('3 zakładki');
    expect(i18n.t('common:plurals.tabs', { count: 10 })).toBe('10 zakładek');
  });

  it('switches UI language immediately between PL and EN', async () => {
    await setUiLanguage('pl');
    expect(i18n.t('settings:language.sectionTitle')).toBe('Ustawienia języka');

    await setUiLanguage('en');
    expect(i18n.t('settings:language.sectionTitle')).toBe('Language Settings');
    expect(i18n.t('common:plurals.models', { count: 1 })).toBe('1 model');
    expect(i18n.t('common:plurals.models', { count: 5 })).toBe('5 models');
  });

  it('validates LanguagePreferencesSchema with separate uiLanguage and aiLanguage', () => {
    const parsed = LanguagePreferencesSchema.parse({
      uiLanguage: 'en',
      aiLanguage: 'pl',
    });
    expect(parsed.uiLanguage).toBe('en');
    expect(parsed.aiLanguage).toBe('pl');
  });
});

import { describe, expect, it } from 'vitest';
import { SupportedLanguageSchema } from '@myagent/shared';

describe('desktop workspace smoke test', () => {
  it('recognizes supported PL and EN languages', () => {
    expect(SupportedLanguageSchema.parse('pl')).toBe('pl');
    expect(SupportedLanguageSchema.parse('en')).toBe('en');
  });
});

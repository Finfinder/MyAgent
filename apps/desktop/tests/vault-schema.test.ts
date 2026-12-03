import { describe, expect, it } from 'vitest';
import {
  VaultEntrySummarySchema,
  VaultEntryTypeSchema,
  VaultProtectionModeSchema,
  VaultStatusSchema,
} from '@myagent/shared';
import { buildSubmittedSecrets } from '../src/components/settings/CredentialVaultCard';

describe('credential vault shared schemas', () => {
  it('accepts all 5 required secret entry types', () => {
    for (const entryType of [
      'api_key',
      'oauth_token',
      'smtp_imap',
      'cloud_storage',
      'website_login',
    ]) {
      expect(VaultEntryTypeSchema.parse(entryType)).toBe(entryType);
    }
    expect(VaultEntryTypeSchema.safeParse('plaintext').success).toBe(false);
  });

  it('validates vault status and non-secret metadata summary', () => {
    const status = VaultStatusSchema.parse({
      locked: false,
      protectionMode: VaultProtectionModeSchema.parse('master_password'),
      entryCount: 3,
      windowsHelloAvailable: true,
    });
    expect(status.protectionMode).toBe('master_password');

    const summary = VaultEntrySummarySchema.parse({
      id: 'abc-123',
      handle: 'vault://abc-123',
      entryType: 'website_login',
      name: 'GitHub',
      serviceUrl: 'https://github.com',
      createdAt: '2026-12-03 12:00:00',
      updatedAt: '2026-12-03 12:00:00',
    });
    expect(summary.handle).toBe('vault://abc-123');
    expect(
      VaultEntrySummarySchema.safeParse({ ...summary, handle: 'http://bad' }).success,
    ).toBe(false);
  });

  it('preserves leading and trailing whitespace in submitted secrets while omitting blank fields', () => {
    const submitted = buildSubmittedSecrets('website_login', {
      username: ' alice ',
      password: '  trailing-space-pass ',
      totpSeed: '   ',
    });
    expect(submitted).toEqual({
      username: ' alice ',
      password: '  trailing-space-pass ',
    });
  });
});

import { describe, expect, it } from 'vitest';
import { FsAccessTierSchema, FsPolicyRuleSchema, ShadowBackupEntrySchema } from '@myagent/shared';

describe('filesystem policy & shadow backup schemas', () => {
  it('accepts only the 3 defined access tiers (ro, rw_no_delete, full)', () => {
    expect(FsAccessTierSchema.parse('ro')).toBe('ro');
    expect(FsAccessTierSchema.parse('rw_no_delete')).toBe('rw_no_delete');
    expect(FsAccessTierSchema.parse('full')).toBe('full');
    expect(FsAccessTierSchema.safeParse('admin').success).toBe(false);
  });

  it('validates policy rule and shadow backup payloads', () => {
    const policy = FsPolicyRuleSchema.parse({
      id: 'policy-1',
      rootPath: 'C:\\Projects\\MyApp',
      tier: 'rw_no_delete',
      softDelete: true,
      label: 'MyApp',
      createdAt: '2026-12-03 18:45:00',
      updatedAt: '2026-12-03 18:45:00',
    });
    expect(policy.tier).toBe('rw_no_delete');

    const backup = ShadowBackupEntrySchema.parse({
      id: 'bak-1',
      policyId: 'policy-1',
      originalPath: 'C:\\Projects\\MyApp\\README.md',
      backupPath: 'C:\\Users\\Test\\.myagent\\trash-history\\bak-1.bak',
      sizeBytes: 1024,
      reason: 'pre_write',
      createdAt: '2026-12-03 18:45:00',
      restoredAt: null,
    });
    expect(backup.reason).toBe('pre_write');
  });
});

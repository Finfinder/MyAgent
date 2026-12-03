import { describe, expect, it } from 'vitest';
import {
  CommandAssessmentSchema,
  CommandSubmissionResultSchema,
  HitlApprovalRequestSchema,
  NtfsAclStatusSchema,
} from '@myagent/shared';

describe('command guard & HITL shared schemas', () => {
  it('validates command assessment, HITL approval queue item, and NTFS ACL status', () => {
    const assessment = CommandAssessmentSchema.parse({
      command: 'Remove-Item notes.md',
      dialect: 'powershell',
      workingDir: 'C:\\Work',
      effectivePolicyTier: 'rw_no_delete',
      riskLevel: 'destructive',
      decision: 'block',
      reasons: ['destructive_command:remove-item', 'rw_no_delete_blocks_delete'],
      detectedCommands: ['remove-item'],
    });
    expect(assessment.decision).toBe('block');

    const approval = HitlApprovalRequestSchema.parse({
      id: 'hitl-1',
      actor: 'agent-1',
      dialect: 'bash',
      command: 'curl https://api.example.com',
      workingDir: 'C:\\Work',
      riskLevel: 'network',
      reasons: ['network_command:curl'],
      status: 'pending',
      decisionNote: null,
      createdAt: '2026-12-03 20:30:00',
      decidedAt: null,
    });
    const submission = CommandSubmissionResultSchema.parse({
      assessment: { ...assessment, riskLevel: 'network', decision: 'require_approval' },
      approval,
    });
    expect(submission.approval?.status).toBe('pending');

    const acl = NtfsAclStatusSchema.parse({
      supported: true,
      policyId: 'policy-1',
      rootPath: 'C:\\Work',
      denyDeleteActive: true,
      details: 'Applied Windows NTFS DENY (OI)(CI)(DE,DC) ACE',
    });
    expect(acl.denyDeleteActive).toBe(true);
  });
});

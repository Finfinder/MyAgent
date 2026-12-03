import { describe, expect, it } from 'vitest';
import {
  SandboxConfigSchema,
  SandboxEnvironmentStatusSchema,
  SandboxExecutionResultSchema,
} from '@myagent/shared';

describe('Sandbox Manager schemas', () => {
  it('validates environment probes, config, and execution results', () => {
    const env = SandboxEnvironmentStatusSchema.parse({
      platform: 'windows',
      recommendedBackend: 'windows_native',
      backends: [
        {
          backend: 'docker',
          available: false,
          version: null,
          details: 'Docker daemon not running',
        },
        {
          backend: 'windows_native',
          available: true,
          version: 'AppContainer + Job Objects',
          details: 'Zero-config Windows kernel isolation',
        },
      ],
    });
    expect(env.recommendedBackend).toBe('windows_native');

    const cfg = SandboxConfigSchema.parse({
      preferredBackend: 'auto',
      memoryLimitMb: 512,
      cpuLimitPercent: 50,
      maxProcesses: 32,
      timeoutSeconds: 30,
      networkEnabled: false,
      containerImage: 'alpine:3.20',
    });
    expect(cfg.networkEnabled).toBe(false);

    const res = SandboxExecutionResultSchema.parse({
      runId: 'sbx-1234',
      backendUsed: 'windows_native',
      exitCode: 0,
      timedOut: false,
      stdout: 'sandbox_ready\n',
      stderr: '',
      durationMs: 55,
      scratchDir: 'C:\\Temp\\myagent-sandboxes\\sbx-1234',
      networkEnabled: false,
      mountsApplied: [
        {
          hostPath: 'C:\\Work\\DocsRO',
          containerPath: '/mnt/docs',
          mode: 'ro',
        },
      ],
    });
    expect(res.mountsApplied).toHaveLength(1);
  });

  it('rejects out-of-range memory or CPU sandbox limits', () => {
    expect(() =>
      SandboxConfigSchema.parse({
        preferredBackend: 'auto',
        memoryLimitMb: 16,
        cpuLimitPercent: 50,
        maxProcesses: 32,
        timeoutSeconds: 30,
        networkEnabled: false,
        containerImage: 'alpine:3.20',
      }),
    ).toThrow();
  });
});

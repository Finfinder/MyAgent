import { describe, expect, it } from 'vitest';
import {
  LlamaBinaryStatusSchema,
  LlamaInstallProgressSchema,
  LlamaModelConfigSchema,
  LlamaSlotStatusSchema,
} from '@myagent/shared';

describe('llama-server manager Zod contracts', () => {
  it('validates binary status, model config, and live slot telemetry schemas', () => {
    const binStatus = LlamaBinaryStatusSchema.parse({
      recommendedBackend: 'cuda',
      detectedGpuSummary: 'NVIDIA GeForce RTX 4090',
      installedBinaries: [
        {
          backend: 'cuda',
          versionTag: 'b5120',
          assetName: 'llama-b5120-bin-win-cuda-12.4-x64.zip',
          binaryPath: 'C:\\MyAgent\\binaries\\llama-server\\cuda\\b5120\\llama-server.exe',
          sha256: 'a'.repeat(64),
          installedAt: '2026-12-04 01:00:00',
          updatedAt: '2026-12-04 01:00:00',
          existsOnDisk: true,
        },
      ],
      latestRelease: {
        backend: 'cuda',
        versionTag: 'b5120',
        assetName: 'llama-b5120-bin-win-cuda-12.4-x64.zip',
        downloadUrl:
          'https://github.com/ggml-org/llama.cpp/releases/download/b5120/llama-b5120-bin-win-cuda-12.4-x64.zip',
        expectedSha256: 'a'.repeat(64),
        sizeBytes: 98500000,
        updateAvailable: false,
      },
    });
    expect(binStatus.recommendedBackend).toBe('cuda');

    const cfg = LlamaModelConfigSchema.parse({
      id: 'slot-1',
      name: 'Qwen2.5-Coder-7B',
      role: 'chat',
      modelPath: 'C:\\Models\\qwen2.5-coder-7b.gguf',
      backend: 'auto',
      ctxSize: 16384,
      nGpuLayers: 999,
      flashAttn: 'on',
      kvCacheTypeK: 'q8_0',
      kvCacheTypeV: 'q4_0',
      promptCaching: true,
      chatTemplate: '{% for m in messages %}{{ m.content }}{% endfor %}',
      samplingPreset: 'coding',
      temperature: 0.15,
      topP: 0.9,
      topK: 40,
      repeatPenalty: 1.05,
      parallelSlots: 2,
      port: 18081,
      createdAt: '2026-12-04 01:00:00',
      updatedAt: '2026-12-04 01:00:00',
    });
    expect(cfg.flashAttn).toBe('on');

    const slot = LlamaSlotStatusSchema.parse({
      configId: 'slot-1',
      name: 'Qwen2.5-Coder-7B',
      role: 'chat',
      backend: 'cuda',
      state: 'running',
      port: 18081,
      pid: 4321,
      endpointUrl: 'http://127.0.0.1:18081',
      startedAtEpochMs: 1733275000000,
      lastError: null,
      metrics: {
        promptTokensPerSec: 320.5,
        predictedTokensPerSec: 58.4,
        kvCacheUsedTokens: 4096,
        kvCacheTotalTokens: 16384,
        kvCacheUsagePercent: 25,
        vramUsedMb: 6144,
        vramTotalMb: 24576,
        activeRequests: 1,
        healthOk: true,
      },
      recentLogs: ['[llama-server] ready'],
    });
    expect(slot.metrics.predictedTokensPerSec).toBe(58.4);

    const prog = LlamaInstallProgressSchema.parse({
      active: true,
      backend: 'cuda',
      versionTag: 'b12973',
      stage: 'downloading_cudart',
      assetName: 'cudart-llama-bin-win-cuda-12.4-x64.zip',
      downloadedBytes: 150_000_000,
      totalBytes: 391_000_000,
      percent: 38.4,
      speedBytesPerSec: 22_500_000,
      stepIndex: 2,
      stepCount: 2,
      message: null,
    });
    expect(prog.stage).toBe('downloading_cudart');
  });
});

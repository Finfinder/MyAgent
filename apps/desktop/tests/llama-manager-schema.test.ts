import { describe, expect, it } from 'vitest';
import {
  HfDownloadProgressSchema,
  HfModelDetailSchema,
  HfSupportedFormatsSchema,
  HfTokenStatusSchema,
  LlamaBinaryStatusSchema,
  LlamaInstallProgressSchema,
  LlamaModelConfigSchema,
  LlamaSlotStatusSchema,
  VramEstimateResponseSchema,
} from '@myagent/shared';

describe('llama-server & Hugging Face Model Hub Zod contracts', () => {
  it('validates binary status, extended model config, and live slot telemetry schemas', () => {
    const binStatus = LlamaBinaryStatusSchema.parse({
      recommendedBackend: 'cuda',
      supportedBackends: ['cuda', 'vulkan', 'cpu'],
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
      repoId: 'unsloth/Qwen2.5-Coder-7B-GGUF',
      quantTag: 'Q4_K_M',
      vramBudgetPct: 95,
      gpuMemoryMode: 'default',
      visionEnabled: false,
      mmprojPath: null,
      speculativeDecoding: 'off',
      batchSize: 2048,
      ubatchSize: 512,
      tensorParallelism: false,
      reasoningBudget: null,
      reasoningBudgetMessage: null,
      mmapMode: 'auto',
      checkpoints: null,
      cacheRamMb: null,
      extraArgs: '--rope-scaling yarn',
      alwaysLoadWithSettings: true,
      targetTab: 'chats',
      assignedModules: ['chats', 'agents'],
      createdAt: '2026-12-04 01:00:00',
      updatedAt: '2026-12-04 01:00:00',
    });
    expect(cfg.flashAttn).toBe('on');
    expect(cfg.targetTab).toBe('chats');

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

  it('validates Hugging Face Hub, VRAM calculator, download progress, and token schemas', () => {
    const formats = HfSupportedFormatsSchema.parse({
      os: 'windows',
      arch: 'x86_64',
      recommendedBackend: 'cuda',
      supportedBackends: ['cuda', 'vulkan', 'cpu'],
      formats: ['gguf'],
    });
    expect(formats.formats).toEqual(['gguf']);

    const vram = VramEstimateResponseSchema.parse({
      gpuMemoryGib: 5.4,
      totalMemoryGib: 5.4,
      availableVramGib: 8.0,
      availableRamGib: 32.0,
      weightsGib: 4.5,
      kvCacheGib: 0.55,
      computeOverheadGib: 0.35,
      visionProjectorGib: 0,
      fitStatus: 'fits_vram',
      exceedsGpu: false,
      recommendedGpuLayers: 999,
    });
    expect(vram.fitStatus).toBe('fits_vram');

    const dl = HfDownloadProgressSchema.parse({
      downloadId: 'dl-1',
      repoId: 'unsloth/Qwen3-8B-GGUF',
      quantId: 'UD-Q4_K_M',
      filename: 'Qwen3-8B-UD-Q4_K_M.gguf',
      transportUsed: 'auto',
      status: 'completed',
      currentPart: 1,
      totalParts: 1,
      downloadedBytes: 4_800_000_000,
      totalBytes: 4_800_000_000,
      speedBytesPerSec: null,
      percent: 100,
      sha256Verified: true,
      localPath: 'C:\\Models\\Qwen3-8B-UD-Q4_K_M.gguf',
      error: null,
    });
    expect(dl.sha256Verified).toBe(true);

    const token = HfTokenStatusSchema.parse({
      configured: true,
      vaultLocked: false,
      username: 'rafal_dev',
      tokenPreview: 'hf_ab••••••••',
      verifiedAt: '2026-12-04 21:00:00',
    });
    expect(token.username).toBe('rafal_dev');

    const detail = HfModelDetailSchema.parse({
      summary: {
        id: 'unsloth/Qwen3-8B-GGUF',
        repoName: 'Qwen3-8B-GGUF',
        author: 'unsloth',
        verifiedAuthor: true,
        pipelineTag: 'text-generation',
        capabilities: ['text', 'reasoning'],
        formats: ['gguf'],
        baseModel: 'Qwen/Qwen3-8B',
        likes: 1200,
        downloads: 54000,
        lastModified: '2026-12-04T10:00:00Z',
        createdAt: '2026-11-20T10:00:00Z',
        paramsBillions: 8,
        contextLength: 131072,
        license: 'apache-2.0',
        isGated: false,
        isPrivate: false,
        onDevice: true,
        isPinned: true,
        localSizeBytes: 4_800_000_000,
      },
      quantizations: [
        {
          id: 'UD-Q4_K_M',
          filename: 'Qwen3-8B-UD-Q4_K_M.gguf',
          quantTag: 'UD-Q4_K_M',
          format: 'gguf',
          sizeBytes: 4_800_000_000,
          partFilenames: ['Qwen3-8B-UD-Q4_K_M.gguf'],
          partCount: 1,
          sha256: 'b'.repeat(64),
          vramEstimateGb: 5.4,
          ramEstimateGb: 5.4,
          fitStatus: 'fits_vram',
          onDevice: true,
          localPath: 'C:\\Models\\Qwen3-8B-UD-Q4_K_M.gguf',
          mmprojFilename: null,
        },
      ],
      readmeMarkdown: '# Qwen3-8B-GGUF\nFast local model.',
      defaultQuantId: 'UD-Q4_K_M',
    });
    expect(detail.quantizations[0].quantTag).toBe('UD-Q4_K_M');
  });
});

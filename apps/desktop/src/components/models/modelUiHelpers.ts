import type {
  HfCapability,
  LlamaModelConfigInput,
  LlamaModelRole,
  ModelAssignedModule,
  ModelTargetTab,
  VramFitStatus,
} from '@myagent/shared';

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0 B';
  }
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  const decimals = val >= 10 || idx <= 1 ? 0 : 1;
  return `${val.toFixed(decimals)} ${units[idx]}`;
}

export function formatCompactCount(count: number): string {
  if (count >= 1_000_000) {
    return `${(count / 1_000_000).toFixed(1)}M`;
  }
  if (count >= 1_000) {
    return `${(count / 1_000).toFixed(1)}K`;
  }
  return String(count);
}

export function formatRelativeTime(iso: string | null): string {
  if (!iso) return '—';
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return '—';
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 3600) return `${Math.max(1, Math.floor(diffSec / 60))}m`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h`;
  if (diffSec < 86400 * 30) return `${Math.floor(diffSec / 86400)}d`;
  return `${Math.floor(diffSec / (86400 * 30))}mo`;
}

export function formatMonthYear(iso: string | null, locale: string): string {
  if (!iso) return '—';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '—';
  return new Intl.DateTimeFormat(locale === 'pl' ? 'pl-PL' : 'en-US', {
    month: 'short',
    year: 'numeric',
  }).format(date);
}

export function getAuthorAccent(author: string): { bg: string; text: string; initials: string } {
  const lower = author.toLowerCase();
  const initials = author.slice(0, 2).toUpperCase();
  if (lower.includes('unsloth')) {
    return {
      bg: 'bg-emerald-500/15 border-emerald-500/40',
      text: 'text-emerald-400',
      initials: 'UN',
    };
  }
  if (lower.includes('qwen')) {
    return { bg: 'bg-indigo-500/15 border-indigo-500/40', text: 'text-indigo-400', initials: 'QW' };
  }
  if (lower.includes('meta')) {
    return { bg: 'bg-blue-500/15 border-blue-500/40', text: 'text-blue-400', initials: 'MT' };
  }
  if (lower.includes('google')) {
    return { bg: 'bg-amber-500/15 border-amber-500/40', text: 'text-amber-400', initials: 'GG' };
  }
  if (lower.includes('nvidia')) {
    return { bg: 'bg-lime-500/15 border-lime-500/40', text: 'text-lime-400', initials: 'NV' };
  }
  if (lower.includes('deepseek')) {
    return { bg: 'bg-sky-500/15 border-sky-500/40', text: 'text-sky-400', initials: 'DS' };
  }
  if (lower.includes('mistral')) {
    return { bg: 'bg-orange-500/15 border-orange-500/40', text: 'text-orange-400', initials: 'MS' };
  }
  if (lower.includes('bartowski') || lower.includes('ggml')) {
    return { bg: 'bg-violet-500/15 border-violet-500/40', text: 'text-violet-400', initials };
  }
  return { bg: 'bg-zinc-500/15 border-zinc-500/30', text: 'text-zinc-300', initials };
}

export function fitStatusTone(status: VramFitStatus): {
  badge: string;
  icon: string;
  dot: string;
} {
  switch (status) {
    case 'fits_vram':
      return {
        badge: 'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300',
        icon: 'text-emerald-500',
        dot: 'bg-emerald-500',
      };
    case 'partial_offload':
      return {
        badge: 'border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300',
        icon: 'text-sky-400',
        dot: 'bg-sky-400',
      };
    case 'cpu_only':
      return {
        badge: 'border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300',
        icon: 'text-amber-400',
        dot: 'bg-amber-400',
      };
    case 'too_large':
      return {
        badge: 'border-rose-500/40 bg-rose-500/10 text-rose-700 dark:text-rose-300',
        icon: 'text-rose-500',
        dot: 'bg-rose-500',
      };
  }
}

export function getCompatibleModulesForCapabilities(
  capabilities: HfCapability[],
): ModelAssignedModule[] {
  const modules: ModelAssignedModule[] = [];
  const pushUnique = (mod: ModelAssignedModule) => {
    if (!modules.includes(mod)) {
      modules.push(mod);
    }
  };

  if (
    capabilities.includes('text') ||
    capabilities.includes('vision') ||
    capabilities.includes('reasoning') ||
    capabilities.includes('audio')
  ) {
    pushUnique('chats');
    pushUnique('agents');
  }
  if (capabilities.includes('image_gen')) {
    pushUnique('images');
  }
  if (capabilities.includes('video_gen')) {
    pushUnique('video');
  }
  if (capabilities.includes('embeddings')) {
    pushUnique('rag');
  }

  if (modules.length === 0) {
    pushUnique('chats');
    pushUnique('agents');
  }
  return modules;
}

export function getCompatibleTargetTabsForCapabilities(
  capabilities: HfCapability[],
): ModelTargetTab[] {
  return [...getCompatibleModulesForCapabilities(capabilities), 'models'];
}

export function inferCapabilitiesFromRole(role: LlamaModelRole): HfCapability[] {
  switch (role) {
    case 'image_gen':
      return ['image_gen'];
    case 'video_gen':
      return ['video_gen'];
    case 'embedding':
      return ['embeddings'];
    case 'vision':
      return ['vision'];
    default:
      return ['text'];
  }
}

export function inferTargetTabFromCapabilities(capabilities: HfCapability[]): ModelTargetTab {
  if (capabilities.includes('image_gen')) return 'images';
  if (capabilities.includes('video_gen')) return 'video';
  if (capabilities.includes('embeddings')) return 'rag';
  return 'chats';
}

export function inferRoleFromCapabilities(capabilities: HfCapability[]): LlamaModelRole {
  if (capabilities.includes('image_gen')) return 'image_gen';
  if (capabilities.includes('video_gen')) return 'video_gen';
  if (capabilities.includes('embeddings')) return 'embedding';
  if (capabilities.includes('vision')) return 'vision';
  return 'chat';
}

export function buildCliPreview(config: LlamaModelConfigInput): string {
  const args = [
    'llama-server',
    '--host 127.0.0.1',
    `--model "${config.modelPath}"`,
    `--ctx-size ${config.ctxSize}`,
    `--n-gpu-layers ${config.nGpuLayers}`,
    `--flash-attn ${config.flashAttn}`,
    `--cache-type-k ${config.kvCacheTypeK}`,
    `--cache-type-v ${config.kvCacheTypeV}`,
    `--parallel ${config.parallelSlots}`,
    `--cache-reuse ${config.promptCaching ? 256 : 0}`,
  ];
  if (config.role === 'embedding') args.push('--embeddings --pooling mean');
  if (config.visionEnabled && config.mmprojPath) args.push(`--mmproj "${config.mmprojPath}"`);
  if (config.batchSize) args.push(`--batch-size ${config.batchSize}`);
  if (config.ubatchSize) args.push(`--ubatch-size ${config.ubatchSize}`);
  if (config.tensorParallelism) args.push('--split-mode row');
  if (config.reasoningBudget !== null && config.reasoningBudget !== undefined) {
    args.push(`--reasoning-budget ${config.reasoningBudget}`);
  }
  if (config.mmapMode === 'mlock') args.push('--mlock');
  if (config.mmapMode === 'none') args.push('--no-mmap');
  if (config.cacheRamMb) args.push(`--cache-ram ${config.cacheRamMb}`);
  if (config.extraArgs?.trim()) args.push(config.extraArgs.trim());
  return args.join(' ');
}

export function stripYamlFrontmatter(markdown: string): string {
  const trimmed = markdown.trimStart();
  if (!trimmed.startsWith('---')) {
    return trimmed;
  }
  const endIdx = trimmed.indexOf('\n---', 3);
  if (endIdx === -1) {
    return trimmed;
  }
  return trimmed.slice(endIdx + 4).trim();
}

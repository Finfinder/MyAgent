import {
  AudioLines,
  Check,
  Eye,
  Film,
  Grid2x2,
  Image as ImageIcon,
  Lightbulb,
  Type,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { HfCapability } from '@myagent/shared';

export const PARAM_STOPS = [0, 6, 12, 32, 128, 500] as const;
export const PARAM_LABELS = ['<1B', '6B', '12B', '32B', '128B', '>500B'] as const;

export const CONTEXT_STOPS = [0, 32, 64, 128, 256, 1024] as const;
export const CONTEXT_LABELS = ['<16K', '32K', '64K', '128K', '256K', '>1M'] as const;

export interface ModelFilterState {
  capabilities: HfCapability[];
  minParamIdx: number;
  maxParamIdx: number;
  minContextIdx: number;
  maxContextIdx: number;
}

export const DEFAULT_MODEL_FILTERS: ModelFilterState = {
  capabilities: [],
  minParamIdx: 0,
  maxParamIdx: PARAM_STOPS.length - 1,
  minContextIdx: 0,
  maxContextIdx: CONTEXT_STOPS.length - 1,
};

interface ModelFiltersPopoverProps {
  filters: ModelFilterState;
  onChange: (next: ModelFilterState) => void;
  onReset: () => void;
}

const CAPABILITY_ITEMS: { id: HfCapability; icon: typeof Type }[] = [
  { id: 'text', icon: Type },
  { id: 'reasoning', icon: Lightbulb },
  { id: 'vision', icon: Eye },
  { id: 'audio', icon: AudioLines },
  { id: 'embeddings', icon: Grid2x2 },
  { id: 'image_gen', icon: ImageIcon },
  { id: 'video_gen', icon: Film },
];

interface DualRangeSliderProps {
  labels: readonly string[];
  minIdx: number;
  maxIdx: number;
  ariaLabel: string;
  onChangeMin: (next: number) => void;
  onChangeMax: (next: number) => void;
}

function DualRangeSlider({
  labels,
  minIdx,
  maxIdx,
  ariaLabel,
  onChangeMin,
  onChangeMax,
}: DualRangeSliderProps) {
  const maxStep = labels.length - 1;
  const leftPct = (minIdx / maxStep) * 100;
  const rightPct = (maxIdx / maxStep) * 100;

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between text-[10px] text-zinc-500 dark:text-zinc-400">
        {labels.map((lbl, idx) => (
          <button
            key={lbl}
            type="button"
            onClick={() => {
              const distMin = Math.abs(idx - minIdx);
              const distMax = Math.abs(idx - maxIdx);
              if (distMin <= distMax && idx <= maxIdx) {
                onChangeMin(idx);
              } else if (idx >= minIdx) {
                onChangeMax(idx);
              }
            }}
            className={`rounded-full px-1.5 py-0.5 transition-colors ${
              idx === minIdx || idx === maxIdx
                ? 'bg-indigo-600 font-semibold text-white'
                : 'hover:text-zinc-800 dark:hover:text-zinc-200'
            }`}
          >
            {lbl}
          </button>
        ))}
      </div>

      {/* Unified single-track dual-thumb range slider */}
      <div className="relative flex h-5 items-center">
        <div className="h-1.5 w-full rounded-full bg-zinc-200 dark:bg-zinc-700" />
        <div
          className="absolute h-1.5 rounded-full bg-indigo-500"
          style={{ left: `${leftPct}%`, width: `${Math.max(0, rightPct - leftPct)}%` }}
        />
        <input
          type="range"
          min={0}
          max={maxStep}
          step={1}
          value={minIdx}
          aria-label={ariaLabel}
          onChange={(e) => onChangeMin(Math.min(Number(e.target.value), maxIdx))}
          className="pointer-events-none absolute inset-0 h-full w-full appearance-none bg-transparent [&::-webkit-slider-thumb]:pointer-events-auto [&::-webkit-slider-thumb]:h-4 [&::-webkit-slider-thumb]:w-4 [&::-webkit-slider-thumb]:cursor-pointer [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:border-2 [&::-webkit-slider-thumb]:border-indigo-500 [&::-webkit-slider-thumb]:bg-white [&::-webkit-slider-thumb]:shadow-sm"
        />
        <input
          type="range"
          min={0}
          max={maxStep}
          step={1}
          value={maxIdx}
          aria-label={ariaLabel}
          onChange={(e) => onChangeMax(Math.max(Number(e.target.value), minIdx))}
          className="pointer-events-none absolute inset-0 h-full w-full appearance-none bg-transparent [&::-webkit-slider-thumb]:pointer-events-auto [&::-webkit-slider-thumb]:h-4 [&::-webkit-slider-thumb]:w-4 [&::-webkit-slider-thumb]:cursor-pointer [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:border-2 [&::-webkit-slider-thumb]:border-indigo-500 [&::-webkit-slider-thumb]:bg-white [&::-webkit-slider-thumb]:shadow-sm"
        />
      </div>
    </div>
  );
}

export function ModelFiltersPopover({ filters, onChange, onReset }: ModelFiltersPopoverProps) {
  const { t } = useTranslation('models');

  const toggleCapability = (cap: HfCapability) => {
    const exists = filters.capabilities.includes(cap);
    const nextCaps = exists
      ? filters.capabilities.filter((c) => c !== cap)
      : [...filters.capabilities, cap];
    onChange({ ...filters, capabilities: nextCaps });
  };

  return (
    <div
      data-testid="model-filters-popover"
      className="absolute right-0 top-12 z-30 w-[348px] space-y-4 rounded-2xl border border-zinc-200 bg-white p-4 shadow-2xl dark:border-zinc-700/80 dark:bg-zinc-900"
    >
      {/* Capabilities (no Uploader / Datasets only toggles per user spec) */}
      <div>
        <div className="mb-2.5 text-xs font-medium text-zinc-500 dark:text-zinc-400">
          {t('hub.filters.capabilitiesTitle')}
        </div>
        <div className="grid grid-cols-2 gap-2">
          {CAPABILITY_ITEMS.map(({ id, icon: Icon }) => {
            const active = filters.capabilities.includes(id);
            return (
              <button
                key={id}
                type="button"
                onClick={() => toggleCapability(id)}
                data-testid={`filter-cap-${id}`}
                aria-pressed={active}
                className={`flex items-center justify-between gap-2 rounded-full border px-3 py-1.5 text-xs font-medium transition-colors ${
                  active
                    ? 'border-indigo-500 bg-indigo-600/15 text-indigo-700 dark:border-indigo-400 dark:bg-indigo-500/20 dark:text-indigo-200'
                    : 'border-zinc-200 bg-zinc-50 text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700/80 dark:bg-zinc-800/70 dark:text-zinc-200 dark:hover:bg-zinc-800'
                }`}
              >
                <span className="flex items-center gap-1.5 truncate">
                  <Icon className="h-3.5 w-3.5 shrink-0" />
                  <span className="truncate">{t(`hub.filters.capabilities.${id}`)}</span>
                </span>
                {active && <Check className="h-3.5 w-3.5 shrink-0" />}
              </button>
            );
          })}
        </div>
      </div>

      {/* Parameters range */}
      <div className="space-y-2 border-t border-zinc-200 pt-3 dark:border-zinc-800">
        <div className="flex items-center justify-between text-xs">
          <span className="font-medium text-zinc-500 dark:text-zinc-400">
            {t('hub.filters.parametersTitle')}
          </span>
          <span className="font-mono text-[11px] text-zinc-700 dark:text-zinc-200">
            {PARAM_LABELS[filters.minParamIdx]} – {PARAM_LABELS[filters.maxParamIdx]}
          </span>
        </div>
        <DualRangeSlider
          labels={PARAM_LABELS}
          minIdx={filters.minParamIdx}
          maxIdx={filters.maxParamIdx}
          ariaLabel={t('hub.filters.parametersTitle')}
          onChangeMin={(minParamIdx) => onChange({ ...filters, minParamIdx })}
          onChangeMax={(maxParamIdx) => onChange({ ...filters, maxParamIdx })}
        />
      </div>

      {/* Context window range */}
      <div className="space-y-2 border-t border-zinc-200 pt-3 dark:border-zinc-800">
        <div className="flex items-center justify-between text-xs">
          <span className="font-medium text-zinc-500 dark:text-zinc-400">
            {t('hub.filters.contextTitle')}
          </span>
          <span className="font-mono text-[11px] text-zinc-700 dark:text-zinc-200">
            {CONTEXT_LABELS[filters.minContextIdx]} – {CONTEXT_LABELS[filters.maxContextIdx]}
          </span>
        </div>
        <DualRangeSlider
          labels={CONTEXT_LABELS}
          minIdx={filters.minContextIdx}
          maxIdx={filters.maxContextIdx}
          ariaLabel={t('hub.filters.contextTitle')}
          onChangeMin={(minContextIdx) => onChange({ ...filters, minContextIdx })}
          onChangeMax={(maxContextIdx) => onChange({ ...filters, maxContextIdx })}
        />
      </div>

      <div className="flex justify-end border-t border-zinc-200 pt-3 dark:border-zinc-800">
        <button
          type="button"
          onClick={onReset}
          data-testid="filters-reset-btn"
          className="text-xs font-medium text-zinc-500 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-white"
        >
          {t('hub.filters.resetAll')}
        </button>
      </div>
    </div>
  );
}

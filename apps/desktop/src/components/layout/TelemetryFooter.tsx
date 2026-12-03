import { Cpu, Gauge, HardDrive, MemoryStick, Thermometer } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { HardwareTelemetry } from '@myagent/shared';

interface TelemetryFooterProps {
  telemetry: HardwareTelemetry | null;
  collapsed: boolean;
}

export function formatGb(mb: number): string {
  return (mb / 1024).toFixed(1);
}

export function clampPercent(used: number, total: number): number {
  if (!Number.isFinite(used) || !Number.isFinite(total) || total <= 0) {
    return 0;
  }
  return Math.max(0, Math.min(100, Math.round((used / total) * 100)));
}

export function TelemetryFooter({ telemetry, collapsed }: TelemetryFooterProps) {
  const { t } = useTranslation('common');

  const primaryGpu = telemetry?.gpus[0] ?? null;
  const cpuPct = telemetry ? Math.round(telemetry.cpuUsagePercent) : 0;
  const ramPct = telemetry ? clampPercent(telemetry.ramUsedMb, telemetry.ramTotalMb) : 0;
  const gpuUtilPct =
    primaryGpu && primaryGpu.utilizationPercent !== null
      ? Math.max(0, Math.min(100, Math.round(primaryGpu.utilizationPercent)))
      : null;
  const hasVramPair =
    primaryGpu !== null && primaryGpu.vramUsedMb !== null && primaryGpu.vramTotalMb !== null;
  const vramPct =
    hasVramPair && primaryGpu.vramUsedMb !== null && primaryGpu.vramTotalMb !== null
      ? clampPercent(primaryGpu.vramUsedMb, primaryGpu.vramTotalMb)
      : 0;

  if (collapsed) {
    const tooltipLines: string[] = [
      telemetry
        ? `${t('telemetry.cpu')}: ${t('telemetry.percent', { value: cpuPct })}${
            telemetry.cpuTemperatureCelsius !== null
              ? ` (${t('telemetry.tempShort', { temp: Math.round(telemetry.cpuTemperatureCelsius) })})`
              : ''
          }`
        : `${t('telemetry.cpu')}: ${t('telemetry.unavailable')}`,
      telemetry
        ? `${t('telemetry.ram')}: ${t('telemetry.gbPair', {
            used: formatGb(telemetry.ramUsedMb),
            total: formatGb(telemetry.ramTotalMb),
          })}`
        : `${t('telemetry.ram')}: ${t('telemetry.unavailable')}`,
    ];
    if (primaryGpu) {
      const gpuParts: string[] = [primaryGpu.name];
      if (gpuUtilPct !== null) {
        gpuParts.push(t('telemetry.percent', { value: gpuUtilPct }));
      }
      if (primaryGpu.temperatureCelsius !== null) {
        gpuParts.push(
          t('telemetry.tempShort', { temp: Math.round(primaryGpu.temperatureCelsius) }),
        );
      }
      tooltipLines.push(`${t('telemetry.gpu')}: ${gpuParts.join(' · ')}`);

      if (hasVramPair && primaryGpu.vramUsedMb !== null && primaryGpu.vramTotalMb !== null) {
        tooltipLines.push(
          `${t('telemetry.vram')}: ${t('telemetry.gbPair', {
            used: formatGb(primaryGpu.vramUsedMb),
            total: formatGb(primaryGpu.vramTotalMb),
          })}`,
        );
      } else if (primaryGpu.vramTotalMb !== null) {
        tooltipLines.push(
          `${t('telemetry.vram')}: ${t('telemetry.gbTotalOnly', {
            total: formatGb(primaryGpu.vramTotalMb),
          })}`,
        );
      }
    }

    return (
      <div
        title={tooltipLines.join('\n')}
        aria-label={t('telemetry.title')}
        className="flex flex-col items-center gap-1.5 border-t border-zinc-200 px-2 py-2.5 text-[10px] font-mono text-zinc-600 dark:border-zinc-800/80 dark:text-zinc-400"
      >
        <Cpu className="h-3.5 w-3.5 text-indigo-500 dark:text-indigo-400" />
        <span>{telemetry ? t('telemetry.percent', { value: cpuPct }) : t('status.none')}</span>
        {primaryGpu?.temperatureCelsius !== null && primaryGpu?.temperatureCelsius !== undefined && (
          <span className="text-amber-600 dark:text-amber-400">
            {t('telemetry.tempShort', { temp: Math.round(primaryGpu.temperatureCelsius) })}
          </span>
        )}
      </div>
    );
  }

  return (
    <section
      aria-label={t('telemetry.title')}
      className="space-y-2 border-t border-zinc-200 bg-zinc-100/60 px-3 py-2.5 text-xs dark:border-zinc-800/80 dark:bg-zinc-950/60"
    >
      {/* CPU */}
      <div className="space-y-1">
        <div className="flex items-center justify-between text-[11px]">
          <span className="flex items-center gap-1.5 font-medium text-zinc-700 dark:text-zinc-300">
            <Cpu className="h-3.5 w-3.5 text-indigo-500 dark:text-indigo-400" />
            {t('telemetry.cpu')}
          </span>
          <span className="flex items-center gap-2 font-mono text-zinc-600 dark:text-zinc-400">
            {telemetry?.cpuTemperatureCelsius !== null &&
              telemetry?.cpuTemperatureCelsius !== undefined && (
                <span className="inline-flex items-center gap-0.5 text-amber-600 dark:text-amber-400">
                  <Thermometer className="h-3 w-3" />
                  {t('telemetry.tempShort', { temp: Math.round(telemetry.cpuTemperatureCelsius) })}
                </span>
              )}
            <span>
              {telemetry ? t('telemetry.percent', { value: cpuPct }) : t('telemetry.unavailable')}
            </span>
          </span>
        </div>
        <div className="h-1.5 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
          <div
            className="h-full rounded-full bg-indigo-500 transition-all duration-300"
            style={{ width: `${cpuPct}%` }}
          />
        </div>
      </div>

      {/* RAM */}
      <div className="space-y-1">
        <div className="flex items-center justify-between text-[11px]">
          <span className="flex items-center gap-1.5 font-medium text-zinc-700 dark:text-zinc-300">
            <MemoryStick className="h-3.5 w-3.5 text-emerald-500 dark:text-emerald-400" />
            {t('telemetry.ram')}
          </span>
          <span className="font-mono text-zinc-600 dark:text-zinc-400">
            {telemetry && telemetry.ramTotalMb > 0
              ? t('telemetry.gbPair', {
                  used: formatGb(telemetry.ramUsedMb),
                  total: formatGb(telemetry.ramTotalMb),
                })
              : t('telemetry.unavailable')}
          </span>
        </div>
        <div className="h-1.5 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
          <div
            className="h-full rounded-full bg-emerald-500 transition-all duration-300"
            style={{ width: `${ramPct}%` }}
          />
        </div>
      </div>

      {/* GPU Utilization & Temperature */}
      <div className="space-y-1">
        <div className="flex items-center justify-between text-[11px]">
          <span
            className="flex min-w-0 items-center gap-1.5 font-medium text-zinc-700 dark:text-zinc-300"
            title={primaryGpu?.name}
          >
            <Gauge className="h-3.5 w-3.5 shrink-0 text-violet-500 dark:text-violet-400" />
            <span className="truncate">{t('telemetry.gpu')}</span>
          </span>
          <span className="flex shrink-0 items-center gap-2 font-mono text-zinc-600 dark:text-zinc-400">
            {primaryGpu?.temperatureCelsius !== null &&
              primaryGpu?.temperatureCelsius !== undefined && (
                <span className="inline-flex items-center gap-0.5 text-amber-600 dark:text-amber-400">
                  <Thermometer className="h-3 w-3" />
                  {t('telemetry.tempShort', { temp: Math.round(primaryGpu.temperatureCelsius) })}
                </span>
              )}
            {primaryGpu ? (
              gpuUtilPct !== null ? (
                <span>{t('telemetry.percent', { value: gpuUtilPct })}</span>
              ) : (
                <span className="max-w-[110px] truncate">{primaryGpu.name}</span>
              )
            ) : (
              <span>{t('telemetry.noGpu')}</span>
            )}
          </span>
        </div>
        {gpuUtilPct !== null && (
          <div className="h-1.5 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
            <div
              className="h-full rounded-full bg-violet-500 transition-all duration-300"
              style={{ width: `${gpuUtilPct}%` }}
            />
          </div>
        )}
      </div>

      {/* VRAM (rendered independently of GPU utilization) */}
      {primaryGpu && primaryGpu.vramTotalMb !== null && (
        <div className="space-y-1">
          <div className="flex items-center justify-between text-[11px]">
            <span className="flex items-center gap-1.5 font-medium text-zinc-700 dark:text-zinc-300">
              <HardDrive className="h-3.5 w-3.5 shrink-0 text-sky-500 dark:text-sky-400" />
              {t('telemetry.vram')}
            </span>
            <span className="font-mono text-zinc-600 dark:text-zinc-400">
              {hasVramPair && primaryGpu.vramUsedMb !== null
                ? t('telemetry.gbPair', {
                    used: formatGb(primaryGpu.vramUsedMb),
                    total: formatGb(primaryGpu.vramTotalMb),
                  })
                : t('telemetry.gbTotalOnly', {
                    total: formatGb(primaryGpu.vramTotalMb),
                  })}
            </span>
          </div>
          {hasVramPair && (
            <div className="h-1.5 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
              <div
                className="h-full rounded-full bg-sky-500 transition-all duration-300"
                style={{ width: `${vramPct}%` }}
              />
            </div>
          )}
        </div>
      )}
    </section>
  );
}

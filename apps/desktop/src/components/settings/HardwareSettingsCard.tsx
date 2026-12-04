import { invoke } from '@tauri-apps/api/core';
import { Cpu, Gauge, Thermometer } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  LlamaBinaryStatusSchema,
  type AppSettings,
  type ComputeBackend,
  type HardwareTelemetry,
  type LlamaBackend,
  type LlamaBinaryStatus,
} from '@myagent/shared';
import { formatGb } from '../layout/TelemetryFooter';

interface HardwareSettingsCardProps {
  settings: AppSettings;
  telemetry: HardwareTelemetry | null;
  disabled?: boolean;
  onUpdate: (next: AppSettings) => Promise<void>;
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function HardwareSettingsCard({
  settings,
  telemetry,
  disabled = false,
  onUpdate,
}: HardwareSettingsCardProps) {
  const { t } = useTranslation(['settings', 'common']);
  const [supportedBackends, setSupportedBackends] = useState<LlamaBackend[] | null>(null);
  const [vramInput, setVramInput] = useState(
    settings.vramLimitGb === null ? '' : String(settings.vramLimitGb),
  );
  const [validationError, setValidationError] = useState(false);
  const [saving, setSaving] = useState(false);
  const [savedNotice, setSavedNotice] = useState(false);

  useEffect(() => {
    setVramInput(settings.vramLimitGb === null ? '' : String(settings.vramLimitGb));
  }, [settings.vramLimitGb]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    void invoke<LlamaBinaryStatus>('get_llama_binary_status')
      .then((raw) => {
        if (!active) return;
        const parsed = LlamaBinaryStatusSchema.parse(raw);
        setSupportedBackends(parsed.supportedBackends);
      })
      .catch(() => {
        // Fallback derived below
      });
    return () => {
      active = false;
    };
  }, []);

  const availableBackends = useMemo<ComputeBackend[]>(() => {
    const base: ComputeBackend[] = ['auto', ...(supportedBackends ?? ['cpu'])];
    if (!base.includes(settings.computeBackend)) {
      base.push(settings.computeBackend);
    }
    return base;
  }, [supportedBackends, settings.computeBackend]);

  const isDisabled = disabled || saving;

  const handleBackendChange = async (computeBackend: ComputeBackend) => {
    setSaving(true);
    setSavedNotice(false);
    setValidationError(false);
    try {
      await onUpdate({ ...settings, computeBackend });
      setSavedNotice(true);
    } catch {
      setSavedNotice(false);
    } finally {
      setSaving(false);
    }
  };

  const handleSaveVram = async () => {
    const trimmed = vramInput.trim();
    let parsed: number | null = null;
    if (trimmed !== '') {
      const value = Number(trimmed);
      if (!Number.isFinite(value) || value < 0) {
        setValidationError(true);
        return;
      }
      parsed = value;
    }

    setValidationError(false);
    setSaving(true);
    setSavedNotice(false);
    try {
      await onUpdate({ ...settings, vramLimitGb: parsed });
      setSavedNotice(true);
    } catch {
      setSavedNotice(false);
    } finally {
      setSaving(false);
    }
  };

  return (
    <section className="space-y-5 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h2 className="text-base font-medium text-zinc-900 dark:text-white">
            {t('settings:hardware.sectionTitle')}
          </h2>
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
            {t('settings:hardware.sectionDescription')}
          </p>
        </div>
        {savedNotice && (
          <span className="rounded-md border border-emerald-300 bg-emerald-50 px-2 py-0.5 text-xs text-emerald-700 dark:border-emerald-800/60 dark:bg-emerald-950/50 dark:text-emerald-300">
            {t('settings:hardware.savedNotice')}
          </span>
        )}
      </div>

      <div className="grid gap-4 sm:grid-cols-2">
        <div>
          <label
            htmlFor="compute-backend-select"
            className="block text-xs font-medium uppercase tracking-wider text-zinc-500 dark:text-zinc-400"
          >
            {t('settings:hardware.backendLabel')}
          </label>
          <select
            id="compute-backend-select"
            disabled={isDisabled}
            value={settings.computeBackend}
            onChange={(e) => void handleBackendChange(e.target.value as ComputeBackend)}
            className="mt-1.5 w-full rounded-lg border border-zinc-300 bg-zinc-50 px-3 py-2 text-sm text-zinc-900 focus:border-indigo-500 focus:outline-none dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
          >
            {availableBackends.map((backend) => (
              <option key={backend} value={backend}>
                {t(`settings:hardware.backends.${backend}`)}
              </option>
            ))}
          </select>
          <p className="mt-1.5 text-xs text-zinc-500">{t('settings:hardware.backendHint')}</p>
        </div>

        <div>
          <label
            htmlFor="vram-limit-input"
            className="block text-xs font-medium uppercase tracking-wider text-zinc-500 dark:text-zinc-400"
          >
            {t('settings:hardware.vramLimitLabel')}
          </label>
          <div className="mt-1.5 flex gap-2">
            <input
              id="vram-limit-input"
              type="number"
              min="0"
              step="0.5"
              disabled={isDisabled}
              value={vramInput}
              onChange={(e) => {
                setVramInput(e.target.value);
                setValidationError(false);
              }}
              placeholder={t('settings:hardware.vramLimitPlaceholder')}
              className="w-full rounded-lg border border-zinc-300 bg-zinc-50 px-3 py-2 text-sm text-zinc-900 focus:border-indigo-500 focus:outline-none dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
            />
            <button
              type="button"
              disabled={isDisabled}
              onClick={() => void handleSaveVram()}
              className="shrink-0 rounded-lg border border-indigo-500/50 bg-indigo-600 px-3 py-2 text-xs font-medium text-white transition-colors hover:bg-indigo-500 disabled:cursor-not-allowed disabled:opacity-50"
            >
              {t('settings:hardware.saveVramButton')}
            </button>
          </div>
          {validationError ? (
            <p className="mt-1.5 text-xs text-red-500">{t('settings:hardware.invalidVram')}</p>
          ) : (
            <p className="mt-1.5 text-xs text-zinc-500">{t('settings:hardware.vramLimitHint')}</p>
          )}
        </div>
      </div>

      {/* Detected live hardware & temperatures */}
      <div className="space-y-2.5 border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
          {t('settings:hardware.liveTelemetryTitle')}
        </h3>
        <div className="grid gap-2.5 sm:grid-cols-2">
          <div className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-900/60">
            <div className="flex items-center justify-between text-xs text-zinc-500 dark:text-zinc-400">
              <span className="inline-flex items-center gap-1.5">
                <Cpu className="h-3.5 w-3.5 text-indigo-500" />
                {t('common:telemetry.cpu')}
              </span>
              <span className="font-mono">
                {telemetry
                  ? t('common:telemetry.percent', { value: Math.round(telemetry.cpuUsagePercent) })
                  : t('common:telemetry.unavailable')}
              </span>
            </div>
            <div className="mt-2 flex items-center justify-between text-xs">
              <span className="inline-flex items-center gap-1 text-zinc-500 dark:text-zinc-400">
                <Thermometer className="h-3.5 w-3.5 text-amber-500" />
                {t('settings:hardware.cpuTempLabel')}
              </span>
              <span className="font-mono text-zinc-800 dark:text-zinc-200">
                {telemetry?.cpuTemperatureCelsius !== null &&
                telemetry?.cpuTemperatureCelsius !== undefined
                  ? t('common:telemetry.tempShort', {
                      temp: Math.round(telemetry.cpuTemperatureCelsius),
                    })
                  : t('common:telemetry.unavailable')}
              </span>
            </div>
            {telemetry?.cpuTemperatureSource && (
              <div className="mt-1 flex items-center justify-between text-[11px] text-zinc-500 dark:text-zinc-400">
                <span>{t('settings:hardware.cpuTempSourceLabel')}</span>
                <span className="font-mono">
                  {telemetry.cpuTemperatureSource === 'hwinfo' ||
                  telemetry.cpuTemperatureSource === 'sysinfo' ||
                  telemetry.cpuTemperatureSource === 'acpi-thermal-zone'
                    ? t(`settings:hardware.cpuTempSources.${telemetry.cpuTemperatureSource}`)
                    : telemetry.cpuTemperatureSource}
                </span>
              </div>
            )}
            {telemetry?.cpuTemperatureSource !== 'hwinfo' && (
              <p className="mt-2 text-[11px] leading-relaxed text-zinc-500 dark:text-zinc-400">
                {t('settings:hardware.cpuTempHint')}
              </p>
            )}
          </div>

          {telemetry && telemetry.gpus.length > 0 ? (
            telemetry.gpus.map((gpu, idx) => (
              <div
                key={`${gpu.name}-${idx}`}
                className="rounded-lg border border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-900/60"
              >
                <div className="flex items-center justify-between gap-2 text-xs">
                  <span className="inline-flex min-w-0 items-center gap-1.5 font-medium text-zinc-800 dark:text-zinc-200">
                    <Gauge className="h-3.5 w-3.5 shrink-0 text-violet-500" />
                    <span className="truncate">{gpu.name}</span>
                  </span>
                  {gpu.utilizationPercent !== null && (
                    <span className="shrink-0 font-mono text-zinc-600 dark:text-zinc-400">
                      {t('common:telemetry.percent', {
                        value: Math.round(gpu.utilizationPercent),
                      })}
                    </span>
                  )}
                </div>
                <div className="mt-2 flex items-center justify-between text-xs">
                  <span className="text-zinc-500 dark:text-zinc-400">
                    {t('settings:hardware.vramUsageLabel')}
                  </span>
                  <span className="font-mono text-zinc-800 dark:text-zinc-200">
                    {gpu.vramUsedMb !== null && gpu.vramTotalMb !== null
                      ? t('common:telemetry.gbPair', {
                          used: formatGb(gpu.vramUsedMb),
                          total: formatGb(gpu.vramTotalMb),
                        })
                      : gpu.vramTotalMb !== null
                        ? t('common:telemetry.gbTotalOnly', {
                            total: formatGb(gpu.vramTotalMb),
                          })
                        : t('common:telemetry.unavailable')}
                  </span>
                </div>
                <div className="mt-1 flex items-center justify-between text-xs">
                  <span className="inline-flex items-center gap-1 text-zinc-500 dark:text-zinc-400">
                    <Thermometer className="h-3.5 w-3.5 text-amber-500" />
                    {t('settings:hardware.gpuTempLabel')}
                  </span>
                  <span className="font-mono text-zinc-800 dark:text-zinc-200">
                    {gpu.temperatureCelsius !== null
                      ? t('common:telemetry.tempShort', {
                          temp: Math.round(gpu.temperatureCelsius),
                        })
                      : t('common:telemetry.unavailable')}
                  </span>
                </div>
              </div>
            ))
          ) : (
            <div className="flex items-center justify-center rounded-lg border border-dashed border-zinc-300 p-3 text-xs text-zinc-500 dark:border-zinc-800 dark:text-zinc-400">
              {t('common:telemetry.noGpu')}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}

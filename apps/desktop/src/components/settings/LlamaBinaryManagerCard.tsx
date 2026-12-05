import { invoke } from '@tauri-apps/api/core';
import { Cpu, Download, RefreshCw } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  LlamaBinaryRecordSchema,
  LlamaBinaryStatusSchema,
  LlamaInstallProgressSchema,
  LlamaReleaseInfoSchema,
  type LlamaBackend,
  type LlamaBinaryRecord,
  type LlamaBinaryStatus,
  type LlamaInstallProgress,
  type LlamaReleaseInfo,
} from '@myagent/shared';

interface LlamaBinaryManagerCardProps {
  onBinaryMutated?: () => void;
}

const FALLBACK_BACKENDS: readonly LlamaBackend[] = ['cpu'];

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function LlamaBinaryManagerCard({ onBinaryMutated }: LlamaBinaryManagerCardProps = {}) {
  const { t } = useTranslation('models');
  const [binaryStatus, setBinaryStatus] = useState<LlamaBinaryStatus | null>(null);
  const [selectedBackend, setSelectedBackend] = useState<LlamaBackend>('cuda');
  const [releaseInfo, setReleaseInfo] = useState<LlamaReleaseInfo | null>(null);
  const [installProgress, setInstallProgress] = useState<LlamaInstallProgress | null>(null);
  const [installingBinary, setInstallingBinary] = useState(false);
  const [busy, setBusy] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const backendInitializedRef = useRef(false);

  const refreshStatus = useCallback(async () => {
    if (!isTauriRuntime()) {
      return;
    }
    try {
      const [rawBin, rawProg] = await Promise.all([
        invoke<LlamaBinaryStatus>('get_llama_binary_status'),
        invoke<LlamaInstallProgress>('get_llama_install_progress'),
      ]);
      const parsedBin = LlamaBinaryStatusSchema.parse(rawBin);
      setBinaryStatus(parsedBin);
      if (!backendInitializedRef.current) {
        backendInitializedRef.current = true;
        setSelectedBackend(parsedBin.recommendedBackend);
      }
      if (parsedBin.latestRelease) {
        setReleaseInfo(parsedBin.latestRelease);
      }
      const parsedProg = LlamaInstallProgressSchema.parse(rawProg);
      if (parsedProg.active || parsedProg.stage === 'completed') {
        setInstallProgress(parsedProg);
        setInstallingBinary(parsedProg.active);
      }
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  useEffect(() => {
    if (!isTauriRuntime() || !installingBinary) {
      return;
    }
    let active = true;
    const poll = async () => {
      try {
        const raw = await invoke<LlamaInstallProgress>('get_llama_install_progress');
        if (!active) return;
        const parsed = LlamaInstallProgressSchema.parse(raw);
        setInstallProgress(parsed);
        if (!parsed.active) {
          setInstallingBinary(false);
        }
      } catch {
        // Non-fatal during polling
      }
    };
    void poll();
    const id = window.setInterval(() => void poll(), 250);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [installingBinary]);

  const handleCheckUpdates = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      const raw = await invoke<LlamaReleaseInfo>('check_llama_binary_updates', {
        backend: selectedBackend,
      });
      setReleaseInfo(LlamaReleaseInfoSchema.parse(raw));
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleInstallBinary = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setInstallingBinary(true);
    setErrorMessage(null);
    setInstallProgress({
      active: true,
      backend: selectedBackend,
      versionTag: releaseInfo?.versionTag ?? null,
      stage: 'checking',
      assetName: releaseInfo?.assetName ?? null,
      downloadedBytes: 0,
      totalBytes: releaseInfo?.sizeBytes ?? null,
      percent: 0,
      speedBytesPerSec: null,
      stepIndex: 1,
      stepCount: selectedBackend === 'cuda' ? 2 : 1,
      message: null,
    });
    try {
      const raw = await invoke<LlamaBinaryRecord>('install_llama_binary', {
        backend: selectedBackend,
      });
      LlamaBinaryRecordSchema.parse(raw);
      const finalProg = await invoke<LlamaInstallProgress>('get_llama_install_progress');
      setInstallProgress(LlamaInstallProgressSchema.parse(finalProg));
      await refreshStatus();
      onBinaryMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
      try {
        const errProg = await invoke<LlamaInstallProgress>('get_llama_install_progress');
        setInstallProgress(LlamaInstallProgressSchema.parse(errProg));
      } catch {
        // Ignore
      }
    } finally {
      setInstallingBinary(false);
      setBusy(false);
    }
  };

  const installedForSelected = binaryStatus?.installedBinaries.find(
    (b) => b.backend === selectedBackend && b.existsOnDisk,
  );

  return (
    <section className="space-y-4 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 className="flex items-center gap-2 text-base font-medium text-zinc-900 dark:text-white">
            <Cpu className="h-4 w-4 text-indigo-500" />
            {t('binary.title')}
          </h2>
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">{t('binary.description')}</p>
        </div>
        {binaryStatus && (
          <div className="flex flex-wrap items-center gap-2 text-[11px]">
            <span className="rounded-full border border-indigo-400/50 bg-indigo-50 px-2.5 py-0.5 font-medium text-indigo-700 dark:bg-indigo-950/40 dark:text-indigo-300">
              {t('binary.recommendedBackend', {
                backend: t(`backends.${binaryStatus.recommendedBackend}`),
              })}
            </span>
            <span className="rounded-full border border-zinc-300 bg-zinc-50 px-2.5 py-0.5 font-mono text-zinc-600 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300">
              {t('binary.detectedGpu', { gpu: binaryStatus.detectedGpuSummary })}
            </span>
          </div>
        )}
      </div>

      {errorMessage && (
        <div
          role="alert"
          className="rounded-lg border border-red-300 bg-red-50 p-2.5 text-xs text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300"
        >
          {errorMessage}
        </div>
      )}

      <div className="flex flex-wrap items-end gap-3 rounded-lg border border-zinc-200 bg-zinc-50/70 p-3 dark:border-zinc-800 dark:bg-zinc-900/40">
        <div className="min-w-[200px]">
          <label
            htmlFor="llama-binary-backend"
            className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
          >
            {t('binary.backendSelectLabel')}
          </label>
          <select
            id="llama-binary-backend"
            disabled={busy}
            value={selectedBackend}
            onChange={(e) => {
              setSelectedBackend(e.target.value as LlamaBackend);
              setReleaseInfo(null);
            }}
            className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
          >
            {(binaryStatus?.supportedBackends ?? FALLBACK_BACKENDS).map((b) => (
              <option key={b} value={b}>
                {t(`backends.${b}`)}
              </option>
            ))}
          </select>
        </div>

        <button
          type="button"
          disabled={busy}
          onClick={() => void handleCheckUpdates()}
          className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-3 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
        >
          <RefreshCw className="h-3.5 w-3.5" />
          {t('binary.checkUpdatesButton')}
        </button>

        <button
          type="button"
          disabled={busy}
          onClick={() => void handleInstallBinary()}
          className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
        >
          <Download className="h-3.5 w-3.5" />
          {installedForSelected ? t('binary.updateButton') : t('binary.installButton')}
        </button>

        <div className="ml-auto flex flex-wrap items-center gap-2 text-xs">
          {installedForSelected ? (
            <span
              data-testid="llama-binary-installed-badge"
              className="rounded-full border border-emerald-400/60 bg-emerald-50 px-2.5 py-0.5 text-[11px] font-medium text-emerald-700 dark:bg-emerald-950/40 dark:text-emerald-300"
            >
              {t('binary.installedBadge', { version: installedForSelected.versionTag })}
            </span>
          ) : (
            <span className="rounded-full border border-zinc-300 bg-zinc-100 px-2.5 py-0.5 text-[11px] text-zinc-600 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-400">
              {t('binary.notInstalledBadge', {
                backend: t(`backends.${selectedBackend}`),
              })}
            </span>
          )}

          {releaseInfo && releaseInfo.backend === selectedBackend && (
            <span className="rounded-full border border-sky-400/50 bg-sky-50 px-2.5 py-0.5 text-[11px] font-medium text-sky-700 dark:bg-sky-950/40 dark:text-sky-300">
              {releaseInfo.updateAvailable
                ? t('binary.updateAvailableBadge', { version: releaseInfo.versionTag })
                : t('binary.upToDateBadge', { version: releaseInfo.versionTag })}
            </span>
          )}
        </div>
      </div>

      {/* Live Binary Download / Verification / Extraction Progress */}
      {installProgress && installProgress.stage !== 'idle' && (
        <div
          data-testid="llama-install-progress"
          className="space-y-2 rounded-lg border border-indigo-200/80 bg-indigo-50/50 p-3 text-xs dark:border-indigo-900/60 dark:bg-indigo-950/30"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              {installProgress.stepCount > 0 && (
                <span className="rounded bg-indigo-100 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-indigo-700 dark:bg-indigo-900/60 dark:text-indigo-300">
                  {t('binary.progress.stepLabel', {
                    current: installProgress.stepIndex,
                    total: installProgress.stepCount,
                  })}
                </span>
              )}
              <span className="font-medium text-zinc-900 dark:text-zinc-100">
                {t(`binary.progress.stages.${installProgress.stage}`)}
              </span>
            </div>
            <div className="flex items-center gap-2 font-mono text-[11px] text-zinc-600 dark:text-zinc-300">
              {installProgress.totalBytes && installProgress.totalBytes > 0 ? (
                <span>
                  {t('binary.progress.bytesRatio', {
                    downloaded: (installProgress.downloadedBytes / (1024 * 1024)).toFixed(1),
                    total: (installProgress.totalBytes / (1024 * 1024)).toFixed(1),
                  })}
                </span>
              ) : installProgress.downloadedBytes > 0 ? (
                <span>
                  {t('binary.progress.bytesOnly', {
                    downloaded: (installProgress.downloadedBytes / (1024 * 1024)).toFixed(1),
                  })}
                </span>
              ) : null}
              {installProgress.speedBytesPerSec != null && installProgress.speedBytesPerSec > 0 && (
                <span>
                  {t('binary.progress.speed', {
                    speed: (installProgress.speedBytesPerSec / (1024 * 1024)).toFixed(1),
                  })}
                </span>
              )}
              <span className="font-semibold text-indigo-700 dark:text-indigo-300">
                {t('binary.progress.percent', {
                  percent: Math.round(installProgress.percent),
                })}
              </span>
            </div>
          </div>

          <div
            role="progressbar"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(installProgress.percent)}
            className="h-2 w-full overflow-hidden rounded-full bg-indigo-200/70 dark:bg-zinc-800"
          >
            <div
              className={`h-full rounded-full transition-all duration-150 ${
                installProgress.stage === 'error'
                  ? 'bg-red-500'
                  : installProgress.stage === 'completed'
                    ? 'bg-emerald-500'
                    : 'bg-indigo-600'
              }`}
              style={{ width: `${Math.min(100, Math.max(0, installProgress.percent))}%` }}
            />
          </div>

          {installProgress.assetName && (
            <div className="truncate font-mono text-[10px] text-zinc-500 dark:text-zinc-400">
              {installProgress.assetName}
            </div>
          )}
        </div>
      )}
    </section>
  );
}

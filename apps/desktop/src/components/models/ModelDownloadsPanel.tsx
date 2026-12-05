import { ArrowUpRight, Download, Pause, Play, ShieldCheck, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { HfDownloadProgress } from '@myagent/shared';
import { formatBytes } from './modelUiHelpers';

export const ACTIVE_DOWNLOAD_STATUSES = new Set(['downloading', 'verifying', 'paused']);

export function isActiveDownload(item: HfDownloadProgress): boolean {
  return ACTIVE_DOWNLOAD_STATUSES.has(item.status);
}

export function extractRepoName(repoId: string | null): string {
  if (!repoId) return '';
  const parts = repoId.split('/');
  return parts[parts.length - 1] ?? repoId;
}

interface ModelDownloadsPanelProps {
  downloads: HfDownloadProgress[];
  onSelectModel: (repoId: string, quantId: string | null) => void;
  onPauseDownload: (downloadId: string | null) => void;
  onResumeDownload: (repoId: string, quantId: string) => void;
  onCancelDownload: (downloadId: string | null) => void;
}

export function ModelDownloadsPanel({
  downloads,
  onSelectModel,
  onPauseDownload,
  onResumeDownload,
  onCancelDownload,
}: ModelDownloadsPanelProps) {
  const { t } = useTranslation('models');

  const activeDownloads = downloads.filter(isActiveDownload);
  if (activeDownloads.length === 0) {
    return null;
  }

  const totalDownloaded = activeDownloads.reduce((sum, item) => sum + item.downloadedBytes, 0);
  const allHaveTotal = activeDownloads.every(
    (item) => typeof item.totalBytes === 'number' && item.totalBytes > 0,
  );
  const totalExpected = allHaveTotal
    ? activeDownloads.reduce((sum, item) => sum + (item.totalBytes ?? 0), 0)
    : null;
  const overallPercent =
    totalExpected && totalExpected > 0
      ? Math.min(100, (totalDownloaded / totalExpected) * 100)
      : activeDownloads.reduce((sum, item) => sum + item.percent, 0) / activeDownloads.length;
  const combinedSpeed = activeDownloads.reduce(
    (sum, item) => sum + (item.speedBytesPerSec ?? 0),
    0,
  );
  const isAnyActivelyTransferring = activeDownloads.some(
    (item) => item.status === 'downloading' || item.status === 'verifying',
  );

  return (
    <section
      data-testid="model-downloads-panel"
      className="space-y-4 rounded-2xl border border-indigo-500/30 bg-white p-5 shadow-xs dark:border-indigo-500/30 dark:bg-zinc-950/80"
    >
      {/* Header + Overall Progress Summary */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <div className="flex h-8 w-8 items-center justify-center rounded-xl bg-indigo-500/15 text-indigo-600 dark:text-indigo-400">
            <Download className={`h-4 w-4 ${isAnyActivelyTransferring ? 'animate-pulse' : ''}`} />
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="text-base font-semibold text-zinc-900 dark:text-white">
              {t('downloads.title')}
            </h2>
            <span
              data-testid="downloads-active-count"
              className="rounded-full border border-indigo-500/30 bg-indigo-500/10 px-2.5 py-0.5 text-xs font-medium text-indigo-700 dark:text-indigo-300"
            >
              {t('downloads.inProgressBadge', { count: activeDownloads.length })}
            </span>
          </div>
        </div>

        <div
          data-testid="downloads-overall-summary"
          className="flex flex-wrap items-center gap-3 font-mono text-xs text-zinc-600 dark:text-zinc-300"
        >
          <span>
            {formatBytes(totalDownloaded)}
            {totalExpected ? ` / ${formatBytes(totalExpected)}` : ''}
          </span>
          {combinedSpeed > 0 && (
            <span className="text-indigo-600 dark:text-indigo-400">
              {t('binary.progress.speed', {
                speed: (combinedSpeed / (1024 * 1024)).toFixed(1),
              })}
            </span>
          )}
          <span className="font-semibold text-zinc-900 dark:text-white">
            {t('binary.progress.percent', { percent: overallPercent.toFixed(1) })}
          </span>
        </div>
      </div>

      {/* Combined Overall Progress Bar when downloading multiple models */}
      {activeDownloads.length > 1 && (
        <div
          data-testid="downloads-overall-progress"
          className="space-y-1.5 rounded-xl border border-indigo-500/20 bg-indigo-500/5 px-3.5 py-2.5"
        >
          <div className="flex items-center justify-between text-xs">
            <span className="font-medium text-zinc-700 dark:text-zinc-200">
              {t('downloads.overallProgress')}
            </span>
            <span className="font-mono font-semibold text-indigo-700 dark:text-indigo-300">
              {t('binary.progress.percent', { percent: overallPercent.toFixed(1) })}
            </span>
          </div>
          <div
            role="progressbar"
            aria-label={t('downloads.overallProgress')}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(overallPercent)}
            className="h-2 w-full overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800"
          >
            <div
              className="h-full rounded-full bg-indigo-500 transition-all duration-300"
              style={{ width: `${Math.min(100, Math.max(2, overallPercent))}%` }}
            />
          </div>
        </div>
      )}

      {/* Per-Model Active Download Rows */}
      <div className="space-y-2.5">
        {activeDownloads.map((item) => {
          const idKey = item.downloadId ?? `${item.repoId ?? 'model'}-${item.quantId ?? 'default'}`;
          const repoName = extractRepoName(item.repoId);
          const isPaused = item.status === 'paused';
          const isVerifying = item.status === 'verifying';

          return (
            <div
              key={idKey}
              data-testid={`download-item-${repoName || idKey}`}
              className="space-y-2 rounded-xl border border-zinc-200 bg-zinc-50/90 p-3.5 dark:border-zinc-800 dark:bg-zinc-900/60"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex min-w-0 flex-wrap items-center gap-2">
                  {item.repoId ? (
                    <button
                      type="button"
                      onClick={() => onSelectModel(item.repoId!, item.quantId)}
                      title={t('downloads.jumpToModel')}
                      data-testid={`download-jump-${repoName}`}
                      className="group inline-flex min-w-0 items-center gap-1 text-left text-sm font-semibold text-zinc-900 transition-colors hover:text-indigo-600 dark:text-white dark:hover:text-indigo-400"
                    >
                      <span className="truncate">{repoName}</span>
                      <ArrowUpRight className="h-3.5 w-3.5 shrink-0 opacity-60 transition-transform group-hover:-translate-y-0.5 group-hover:translate-x-0.5 group-hover:opacity-100" />
                    </button>
                  ) : (
                    <span className="truncate text-sm font-semibold text-zinc-900 dark:text-white">
                      {item.filename}
                    </span>
                  )}

                  {item.quantId && (
                    <span className="rounded-md bg-zinc-200/80 px-2 py-0.5 font-mono text-[11px] font-semibold text-zinc-800 dark:bg-zinc-800 dark:text-zinc-200">
                      {item.quantId}
                    </span>
                  )}

                  {item.totalParts > 1 && (
                    <span className="rounded-full bg-indigo-500/15 px-2 py-0.5 text-[11px] font-medium text-indigo-700 dark:text-indigo-300">
                      {t('hub.partProgress', {
                        current: item.currentPart,
                        total: item.totalParts,
                      })}
                    </span>
                  )}

                  <span
                    className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-medium ${
                      isPaused
                        ? 'border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300'
                        : isVerifying
                          ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300'
                          : 'border-indigo-500/30 bg-indigo-500/10 text-indigo-700 dark:text-indigo-300'
                    }`}
                  >
                    {isVerifying && <ShieldCheck className="h-3 w-3" />}
                    {isPaused
                      ? t('downloads.status.paused')
                      : isVerifying
                        ? t('downloads.status.verifying')
                        : t('downloads.status.downloading')}
                  </span>
                </div>

                {/* Per-item controls */}
                <div className="flex shrink-0 items-center gap-1.5">
                  {isPaused && item.repoId && item.quantId ? (
                    <button
                      type="button"
                      onClick={() => onResumeDownload(item.repoId!, item.quantId!)}
                      data-testid={`download-resume-${repoName}`}
                      className="inline-flex items-center gap-1 rounded-lg bg-indigo-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-indigo-500"
                    >
                      <Play className="h-3 w-3 fill-current" />
                      {t('hub.resumeButton')}
                    </button>
                  ) : !isVerifying ? (
                    <button
                      type="button"
                      onClick={() => onPauseDownload(item.downloadId)}
                      data-testid={`download-pause-${repoName}`}
                      className="inline-flex items-center gap-1 rounded-lg border border-zinc-300 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-200 dark:hover:bg-zinc-700"
                    >
                      <Pause className="h-3 w-3" />
                      {t('hub.pauseButton')}
                    </button>
                  ) : null}

                  <button
                    type="button"
                    onClick={() => onCancelDownload(item.downloadId)}
                    aria-label={t('hub.cancelButton')}
                    title={t('hub.cancelButton')}
                    data-testid={`download-cancel-${repoName}`}
                    className="rounded-lg border border-rose-500/40 bg-rose-500/10 p-1.5 text-rose-600 hover:bg-rose-500/20 dark:text-rose-300"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-zinc-500 dark:text-zinc-400">
                <span className="truncate font-mono">{item.filename ?? item.repoId ?? ''}</span>
                <div className="flex shrink-0 items-center gap-2.5 font-mono text-zinc-600 dark:text-zinc-300">
                  <span>
                    {formatBytes(item.downloadedBytes)}
                    {item.totalBytes ? ` / ${formatBytes(item.totalBytes)}` : ''}
                  </span>
                  {item.speedBytesPerSec && item.speedBytesPerSec > 0 && (
                    <span>
                      {t('binary.progress.speed', {
                        speed: (item.speedBytesPerSec / (1024 * 1024)).toFixed(1),
                      })}
                    </span>
                  )}
                  <span className="font-semibold text-zinc-900 dark:text-white">
                    {t('binary.progress.percent', { percent: item.percent.toFixed(1) })}
                  </span>
                </div>
              </div>

              <div
                role="progressbar"
                aria-label={repoName || item.filename || t('downloads.title')}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={Math.round(item.percent)}
                className="h-2 w-full overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800"
              >
                <div
                  className={`h-full rounded-full transition-all duration-300 ${
                    isPaused ? 'bg-amber-500' : isVerifying ? 'bg-emerald-500' : 'bg-indigo-500'
                  }`}
                  style={{ width: `${Math.min(100, Math.max(2, item.percent))}%` }}
                />
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}

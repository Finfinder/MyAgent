import { AlertCircle, ArrowUpRight, CheckCircle2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';

export interface DownloadToastItem {
  id: string;
  kind: 'completed' | 'error';
  repoId: string;
  repoName: string;
  quantId: string | null;
  errorMessage?: string | null;
}

interface DownloadToastContainerProps {
  toasts: DownloadToastItem[];
  onDismiss: (id: string) => void;
  onOpenModel: (repoId: string, quantId: string | null) => void;
}

export function DownloadToastContainer({
  toasts,
  onDismiss,
  onOpenModel,
}: DownloadToastContainerProps) {
  const { t } = useTranslation('models');

  if (toasts.length === 0) {
    return null;
  }

  return (
    <div
      data-testid="download-toast-container"
      aria-live="polite"
      className="pointer-events-none fixed bottom-5 right-5 z-50 flex w-full max-w-sm flex-col gap-2.5"
    >
      {toasts.map((toast) => {
        const displayName = toast.quantId ? `${toast.repoName} (${toast.quantId})` : toast.repoName;
        const isSuccess = toast.kind === 'completed';

        return (
          <div
            key={toast.id}
            role={isSuccess ? 'status' : 'alert'}
            data-testid={`download-toast-${toast.kind}`}
            className={`pointer-events-auto flex items-start gap-3 rounded-2xl border p-4 shadow-2xl backdrop-blur-md transition-all ${
              isSuccess
                ? 'border-emerald-500/40 bg-white/95 text-zinc-900 dark:border-emerald-500/40 dark:bg-zinc-900/95 dark:text-zinc-100'
                : 'border-rose-500/40 bg-white/95 text-zinc-900 dark:border-rose-500/40 dark:bg-zinc-900/95 dark:text-zinc-100'
            }`}
          >
            <div
              className={`mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-xl ${
                isSuccess
                  ? 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400'
                  : 'bg-rose-500/15 text-rose-600 dark:text-rose-400'
              }`}
            >
              {isSuccess ? (
                <CheckCircle2 className="h-4.5 w-4.5" />
              ) : (
                <AlertCircle className="h-4.5 w-4.5" />
              )}
            </div>

            <div className="min-w-0 flex-1 space-y-1.5">
              <div className="text-sm font-semibold text-zinc-900 dark:text-white">
                {isSuccess ? t('downloads.toast.completedTitle') : t('downloads.toast.failedTitle')}
              </div>
              <p className="break-words text-xs leading-relaxed text-zinc-600 dark:text-zinc-300">
                {isSuccess
                  ? t('downloads.toast.completedBody', { name: displayName })
                  : t('downloads.toast.failedBody', {
                      name: displayName,
                      error: toast.errorMessage ?? '',
                    })}
              </p>

              {isSuccess && toast.repoId && (
                <button
                  type="button"
                  onClick={() => {
                    onOpenModel(toast.repoId, toast.quantId);
                    onDismiss(toast.id);
                  }}
                  data-testid="download-toast-open-model"
                  className="mt-1 inline-flex items-center gap-1 rounded-lg bg-emerald-600 px-2.5 py-1 text-xs font-medium text-white transition-colors hover:bg-emerald-500"
                >
                  {t('downloads.toast.openModel')}
                  <ArrowUpRight className="h-3.5 w-3.5" />
                </button>
              )}
            </div>

            <button
              type="button"
              onClick={() => onDismiss(toast.id)}
              aria-label={t('downloads.toast.dismiss')}
              data-testid="download-toast-dismiss"
              className="rounded-lg p-1 text-zinc-400 transition-colors hover:bg-zinc-100 hover:text-zinc-700 dark:hover:bg-zinc-800 dark:hover:text-zinc-200"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        );
      })}
    </div>
  );
}

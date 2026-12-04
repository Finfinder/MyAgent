import { useEffect, useRef, useState } from 'react';
import {
  BadgeCheck,
  Calendar,
  Check,
  ChevronDown,
  Clock,
  Copy,
  Cpu,
  Download,
  ExternalLink,
  FolderOpen,
  Heart,
  Info,
  Layers,
  Lock,
  MoreVertical,
  Pause,
  Pin,
  PinOff,
  Play,
  Scale,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  HfDownloadProgress,
  HfModelDetail,
  HfQuantizationOption,
  LocalModelRecord,
} from '@myagent/shared';
import {
  fitStatusTone,
  formatBytes,
  formatCompactCount,
  formatMonthYear,
  formatRelativeTime,
  getAuthorAccent,
  stripYamlFrontmatter,
} from './modelUiHelpers';

interface ModelDetailPaneProps {
  detail: HfModelDetail | null;
  localMatch: LocalModelRecord | null;
  loading: boolean;
  selectedQuantId: string | null;
  downloadProgress: HfDownloadProgress | null;
  onSelectQuant: (quantId: string) => void;
  onStartDownload: (repoId: string, quantId: string) => void;
  onPauseDownload: () => void;
  onCancelDownload: () => void;
  onOpenRunSettings: (detail: HfModelDetail, quant: HfQuantizationOption) => void;
  onTogglePin: (localId: string, pinned: boolean) => void;
  onRevealInExplorer: (path: string) => void;
  onDeleteLocal: (localId: string) => void;
}

function sanitizeReadmeLine(raw: string): string {
  return (
    raw
      // Convert HTML anchor tags `<a href="...">Label</a>` to markdown links `[Label](url)`
      .replace(/<a\s+[^>]*href=["']([^"']+)["'][^>]*>([\s\S]*?)<\/a>/gi, '[$2]($1)')
      // Remove HTML comments, images, and remaining raw HTML tags
      .replace(/<!--[\s\S]*?-->/g, '')
      .replace(/!\[[^\]]*]\([^)]*\)/g, '')
      .replace(/<img[^>]*>/gi, '')
      .replace(/<\/?[a-z][^>]*>/gi, '')
      .replace(/&nbsp;/gi, ' ')
      .replace(/&amp;/gi, '&')
      .replace(/&lt;/gi, '<')
      .replace(/&gt;/gi, '>')
      .trim()
  );
}

function InlineRichText({ text }: { text: string }) {
  // Parse `[label](https://...)` markdown links and inline `**bold**` safely into React nodes
  const parts = text.split(/(\[[^\]]+\]\(https?:\/\/[^)]+\)|\*\*[^*]+\*\*)/g);
  return (
    <>
      {parts.map((part, idx) => {
        const linkMatch = /^\[([^\]]+)\]\((https?:\/\/[^)]+)\)$/.exec(part);
        if (linkMatch) {
          return (
            <a
              key={idx}
              href={linkMatch[2]}
              target="_blank"
              rel="noreferrer"
              className="font-medium text-indigo-600 underline decoration-indigo-500/40 underline-offset-2 hover:text-indigo-500 dark:text-indigo-400 dark:hover:text-indigo-300"
            >
              {linkMatch[1]}
            </a>
          );
        }
        if (part.startsWith('**') && part.endsWith('**') && part.length > 4) {
          return (
            <strong key={idx} className="font-semibold text-zinc-900 dark:text-zinc-100">
              {part.slice(2, -2)}
            </strong>
          );
        }
        return <span key={idx}>{part}</span>;
      })}
    </>
  );
}

function SimpleMarkdownView({ markdown }: { markdown: string }) {
  const cleaned = stripYamlFrontmatter(markdown);
  const lines = cleaned.split('\n').slice(0, 180);

  return (
    <div className="space-y-2 text-sm leading-relaxed text-zinc-700 dark:text-zinc-300">
      {lines.map((line, idx) => {
        const trimmed = sanitizeReadmeLine(line);
        if (!trimmed || trimmed === '---' || trimmed.startsWith('```')) {
          return null;
        }
        if (trimmed.startsWith('### ')) {
          return (
            <h4 key={idx} className="pt-2 text-sm font-semibold text-zinc-900 dark:text-white">
              <InlineRichText text={trimmed.slice(4)} />
            </h4>
          );
        }
        if (trimmed.startsWith('## ')) {
          return (
            <h3 key={idx} className="pt-3 text-base font-semibold text-zinc-900 dark:text-white">
              <InlineRichText text={trimmed.slice(3)} />
            </h3>
          );
        }
        if (trimmed.startsWith('# ')) {
          return (
            <h2 key={idx} className="pt-2 text-lg font-semibold text-zinc-900 dark:text-white">
              <InlineRichText text={trimmed.slice(2)} />
            </h2>
          );
        }
        if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
          return (
            <div key={idx} className="flex gap-2 pl-2">
              <span className="text-indigo-500">•</span>
              <span className="break-words">
                <InlineRichText text={trimmed.slice(2)} />
              </span>
            </div>
          );
        }
        return (
          <p key={idx} className="break-words text-zinc-600 dark:text-zinc-300">
            <InlineRichText text={trimmed} />
          </p>
        );
      })}
    </div>
  );
}

export function ModelDetailPane({
  detail,
  localMatch,
  loading,
  selectedQuantId,
  downloadProgress,
  onSelectQuant,
  onStartDownload,
  onPauseDownload,
  onCancelDownload,
  onOpenRunSettings,
  onTogglePin,
  onRevealInExplorer,
  onDeleteLocal,
}: ModelDetailPaneProps) {
  const { t, i18n } = useTranslation('models');
  const [quantMenuOpen, setQuantMenuOpen] = useState(false);
  const [actionMenuOpen, setActionMenuOpen] = useState(false);
  const [copiedId, setCopiedId] = useState(false);
  const quantMenuRef = useRef<HTMLDivElement | null>(null);
  const actionMenuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setQuantMenuOpen(false);
    setActionMenuOpen(false);
  }, [detail?.summary.id]);

  useEffect(() => {
    const onPointerDown = (e: MouseEvent) => {
      if (quantMenuRef.current && !quantMenuRef.current.contains(e.target as Node)) {
        setQuantMenuOpen(false);
      }
      if (actionMenuRef.current && !actionMenuRef.current.contains(e.target as Node)) {
        setActionMenuOpen(false);
      }
    };
    window.addEventListener('mousedown', onPointerDown);
    return () => window.removeEventListener('mousedown', onPointerDown);
  }, []);

  if (loading) {
    return (
      <div className="flex h-full min-h-[420px] items-center justify-center p-8 text-sm text-zinc-500 dark:text-zinc-400">
        {t('hub.loadingDetail')}
      </div>
    );
  }

  if (!detail) {
    return (
      <div className="flex h-full min-h-[420px] items-center justify-center p-8 text-center text-sm text-zinc-500 dark:text-zinc-400">
        {t('hub.selectModelPrompt')}
      </div>
    );
  }

  const { summary, quantizations, readmeMarkdown } = detail;
  const accent = getAuthorAccent(summary.author);
  const activeQuant =
    quantizations.find((q) => q.id === selectedQuantId) ??
    quantizations.find((q) => q.id === detail.defaultQuantId) ??
    quantizations[0] ??
    null;

  const activeFit = activeQuant ? fitStatusTone(activeQuant.fitStatus) : null;
  const isThisQuantDownloading =
    downloadProgress !== null &&
    downloadProgress.repoId === summary.id &&
    downloadProgress.quantId === activeQuant?.id &&
    ['downloading', 'verifying', 'paused'].includes(downloadProgress.status);

  const handleCopyRepoId = async () => {
    try {
      await navigator.clipboard.writeText(summary.id);
      setCopiedId(true);
      window.setTimeout(() => setCopiedId(false), 1800);
    } catch {
      // Clipboard unavailable in restricted context
    }
  };

  return (
    <div data-testid="model-detail-pane" className="flex h-full flex-col gap-5 overflow-y-auto p-5">
      {/* Header */}
      <div className="flex items-start gap-3.5">
        <div
          className={`flex h-12 w-12 shrink-0 items-center justify-center rounded-xl border text-base font-bold ${accent.bg} ${accent.text}`}
        >
          {accent.initials}
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h2
              data-testid="detail-repo-name"
              className="truncate text-xl font-semibold tracking-tight text-zinc-900 dark:text-white"
            >
              {summary.repoName}
            </h2>
            <button
              type="button"
              onClick={() => void handleCopyRepoId()}
              title={copiedId ? t('hub.copiedRepoId') : t('hub.copyRepoId')}
              aria-label={t('hub.copyRepoId')}
              className="rounded-md p-1 text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 dark:hover:bg-zinc-800 dark:hover:text-zinc-200"
            >
              {copiedId ? (
                <Check className="h-4 w-4 text-emerald-500" />
              ) : (
                <Copy className="h-4 w-4" />
              )}
            </button>
            <a
              href={`https://huggingface.co/${summary.id}`}
              target="_blank"
              rel="noreferrer"
              title={t('hub.openOnHf')}
              aria-label={t('hub.openOnHf')}
              className="rounded-md p-1 text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 dark:hover:bg-zinc-800 dark:hover:text-zinc-200"
            >
              <ExternalLink className="h-4 w-4" />
            </a>
          </div>

          <div className="mt-0.5 flex flex-wrap items-center gap-2 text-sm text-zinc-500 dark:text-zinc-400">
            <span className="inline-flex items-center gap-1 font-medium text-zinc-700 dark:text-zinc-300">
              {summary.author}
              {summary.verifiedAuthor && <BadgeCheck className="h-4 w-4 text-emerald-500" />}
            </span>
            {summary.isGated && (
              <span className="inline-flex items-center gap-1 rounded-full border border-amber-500/40 bg-amber-500/10 px-2 py-0.5 text-[11px] font-medium text-amber-600 dark:text-amber-300">
                <Lock className="h-3 w-3" />
                {t('hub.gatedBadge')}
              </span>
            )}
            {summary.isPrivate && (
              <span className="inline-flex items-center gap-1 rounded-full border border-indigo-500/40 bg-indigo-500/10 px-2 py-0.5 text-[11px] font-medium text-indigo-600 dark:text-indigo-300">
                {t('hub.privateBadge')}
              </span>
            )}
          </div>
        </div>
      </div>

      {/* Capability & Base model pills */}
      <div className="flex flex-wrap items-center gap-1.5">
        {summary.pipelineTag && (
          <span className="rounded-full border border-zinc-200 bg-zinc-100 px-2.5 py-0.5 text-xs font-medium text-zinc-700 dark:border-zinc-700 dark:bg-zinc-800/80 dark:text-zinc-200">
            {summary.pipelineTag}
          </span>
        )}
        {summary.capabilities.map((cap) => (
          <span
            key={cap}
            className="rounded-full border border-indigo-500/30 bg-indigo-500/10 px-2.5 py-0.5 text-xs font-medium text-indigo-700 dark:text-indigo-300"
          >
            {t(`hub.filters.capabilities.${cap}`)}
          </span>
        ))}
        {summary.baseModel && (
          <span className="inline-flex items-center gap-1 rounded-full border border-zinc-200 bg-zinc-50 px-2.5 py-0.5 text-xs text-zinc-600 dark:border-zinc-700/80 dark:bg-zinc-900 dark:text-zinc-300">
            <Layers className="h-3 w-3 text-zinc-400" />
            <span>{t('hub.baseModelPrefix')}</span>
            <span className="font-mono font-medium text-zinc-800 dark:text-zinc-100">
              {summary.baseModel}
            </span>
          </span>
        )}
      </div>

      {/* Quantization Action Bar (Download / Run + Quant selector + Context menu) */}
      <div className="space-y-2.5">
        {activeQuant ? (
          <div className="relative flex flex-wrap items-center gap-2 rounded-2xl border border-zinc-200 bg-zinc-50 p-2 dark:border-zinc-700/80 dark:bg-zinc-900/90">
            {/* Quant dropdown selector */}
            <div ref={quantMenuRef} className="relative min-w-0 flex-1">
              <button
                type="button"
                onClick={() => setQuantMenuOpen((v) => !v)}
                data-testid="quant-selector-btn"
                className="flex w-full items-center justify-between gap-2 rounded-xl px-3 py-2 text-left transition-colors hover:bg-zinc-200/60 dark:hover:bg-zinc-800/80"
              >
                <div className="flex min-w-0 flex-wrap items-center gap-2">
                  <Info className={`h-4 w-4 shrink-0 ${activeFit?.icon ?? 'text-zinc-400'}`} />
                  <span className="font-mono text-sm font-semibold text-zinc-900 dark:text-white">
                    {activeQuant.quantTag}
                  </span>
                  {activeQuant.onDevice && (
                    <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 text-xs font-medium text-emerald-700 dark:text-emerald-300">
                      <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
                      {t('hub.onDeviceBadge')}
                    </span>
                  )}
                  <span className="inline-flex items-center gap-1 rounded-full bg-sky-500/15 px-2 py-0.5 text-xs font-medium text-sky-700 dark:text-sky-300">
                    <span className="h-1.5 w-1.5 rounded-full bg-sky-400" />
                    {activeQuant.format.toUpperCase()}
                  </span>
                  <span className="text-xs font-mono text-zinc-500 dark:text-zinc-400">
                    {formatBytes(activeQuant.sizeBytes)}
                  </span>
                  {activeQuant.partCount > 1 && (
                    <span className="rounded-full border border-zinc-300 px-1.5 py-0.5 text-[10px] text-zinc-600 dark:border-zinc-700 dark:text-zinc-300">
                      {t('hub.partsBadge', { count: activeQuant.partCount })}
                    </span>
                  )}
                  <span
                    className={`rounded-full border px-2 py-0.5 text-[11px] font-medium ${activeFit?.badge ?? ''}`}
                  >
                    {t(`hub.fit.${activeQuant.fitStatus}`)}
                  </span>
                </div>
                <ChevronDown className="h-4 w-4 shrink-0 text-zinc-400" />
              </button>

              {quantMenuOpen && (
                <div
                  data-testid="quant-dropdown-menu"
                  className="absolute left-0 right-0 top-12 z-30 max-h-72 overflow-y-auto rounded-2xl border border-zinc-200 bg-white p-2 shadow-2xl dark:border-zinc-700 dark:bg-zinc-900"
                >
                  {quantizations.map((q) => {
                    const tone = fitStatusTone(q.fitStatus);
                    const isSelected = q.id === activeQuant.id;
                    return (
                      <button
                        key={q.id}
                        type="button"
                        onClick={() => {
                          onSelectQuant(q.id);
                          setQuantMenuOpen(false);
                        }}
                        data-testid={`quant-option-${q.quantTag}`}
                        className={`flex w-full items-center justify-between gap-2 rounded-xl px-3 py-2 text-left text-xs transition-colors ${
                          isSelected
                            ? 'bg-indigo-600/15 text-indigo-700 dark:bg-indigo-500/20 dark:text-indigo-200'
                            : 'hover:bg-zinc-100 dark:hover:bg-zinc-800'
                        }`}
                      >
                        <div className="flex min-w-0 items-center gap-2">
                          <Info className={`h-3.5 w-3.5 shrink-0 ${tone.icon}`} />
                          <span className="rounded-md bg-zinc-200/70 px-2 py-0.5 font-mono font-semibold text-zinc-900 dark:bg-zinc-800 dark:text-zinc-100">
                            {q.quantTag}
                          </span>
                          <span className={`truncate text-[11px] ${tone.icon}`}>
                            {t(`hub.fit.${q.fitStatus}`)}
                          </span>
                          {q.partCount > 1 && (
                            <span className="text-[10px] text-zinc-400">
                              ({t('hub.partsBadge', { count: q.partCount })})
                            </span>
                          )}
                          {q.onDevice && (
                            <span className="inline-flex items-center gap-1 text-[11px] font-medium text-emerald-500">
                              <Check className="h-3 w-3" />
                              {t('hub.onDeviceBadge')}
                            </span>
                          )}
                        </div>
                        <span className="shrink-0 rounded-full bg-zinc-200/70 px-2.5 py-0.5 font-mono text-[11px] text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300">
                          {formatBytes(q.sizeBytes)}
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Right Action Buttons */}
            <div className="flex shrink-0 items-center gap-1.5">
              {activeQuant.onDevice && localMatch && (
                <div ref={actionMenuRef} className="relative">
                  <button
                    type="button"
                    onClick={() => setActionMenuOpen((v) => !v)}
                    aria-label={t('hub.actions.revealInExplorer')}
                    data-testid="detail-more-menu-btn"
                    className="rounded-full p-2 text-zinc-500 hover:bg-zinc-200 dark:text-zinc-400 dark:hover:bg-zinc-800"
                  >
                    <MoreVertical className="h-4 w-4" />
                  </button>
                  {actionMenuOpen && (
                    <div className="absolute right-0 top-10 z-30 w-52 rounded-xl border border-zinc-200 bg-white p-1.5 shadow-xl dark:border-zinc-700 dark:bg-zinc-900">
                      <button
                        type="button"
                        onClick={() => {
                          onTogglePin(localMatch.id, !localMatch.isPinned);
                          setActionMenuOpen(false);
                        }}
                        className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800"
                      >
                        {localMatch.isPinned ? (
                          <PinOff className="h-3.5 w-3.5" />
                        ) : (
                          <Pin className="h-3.5 w-3.5" />
                        )}
                        {localMatch.isPinned ? t('hub.actions.unpin') : t('hub.actions.pin')}
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          onRevealInExplorer(localMatch.localPath);
                          setActionMenuOpen(false);
                        }}
                        className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800"
                      >
                        <FolderOpen className="h-3.5 w-3.5" />
                        {t('hub.actions.revealInExplorer')}
                      </button>
                      <div className="my-1 border-t border-zinc-200 dark:border-zinc-800" />
                      <button
                        type="button"
                        onClick={() => {
                          onDeleteLocal(localMatch.id);
                          setActionMenuOpen(false);
                        }}
                        className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-rose-600 hover:bg-rose-50 dark:text-rose-400 dark:hover:bg-rose-950/40"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                        {t('hub.actions.delete')}
                      </button>
                    </div>
                  )}
                </div>
              )}

              {activeQuant.onDevice ? (
                <button
                  type="button"
                  onClick={() => onOpenRunSettings(detail, activeQuant)}
                  data-testid="detail-run-btn"
                  className="inline-flex items-center gap-1.5 rounded-full bg-emerald-600 px-5 py-2 text-sm font-semibold text-white shadow-xs transition-colors hover:bg-emerald-500"
                >
                  <Play className="h-4 w-4 fill-current" />
                  {t('hub.runButton')}
                </button>
              ) : isThisQuantDownloading && downloadProgress?.status === 'downloading' ? (
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={onPauseDownload}
                    data-testid="detail-pause-btn"
                    className="inline-flex items-center gap-1.5 rounded-full border border-zinc-300 bg-white px-3.5 py-2 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-200 dark:hover:bg-zinc-700"
                  >
                    <Pause className="h-3.5 w-3.5" />
                    {t('hub.pauseButton')}
                  </button>
                  <button
                    type="button"
                    onClick={onCancelDownload}
                    aria-label={t('hub.cancelButton')}
                    className="rounded-full border border-rose-500/40 bg-rose-500/10 p-2 text-rose-600 hover:bg-rose-500/20 dark:text-rose-300"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  onClick={() => onStartDownload(summary.id, activeQuant.id)}
                  data-testid="detail-download-btn"
                  className="inline-flex items-center gap-1.5 rounded-full bg-indigo-600 px-5 py-2 text-sm font-semibold text-white shadow-xs transition-colors hover:bg-indigo-500"
                >
                  <Download className="h-4 w-4" />
                  {isThisQuantDownloading && downloadProgress?.status === 'paused'
                    ? t('hub.resumeButton')
                    : t('hub.downloadButton')}
                </button>
              )}
            </div>
          </div>
        ) : (
          <div className="rounded-xl border border-zinc-200 bg-zinc-50 p-3 text-xs text-zinc-500 dark:border-zinc-800 dark:bg-zinc-900/50 dark:text-zinc-400">
            {t('hub.noQuantizations')}
          </div>
        )}

        {/* Live Resumable Download Progress Banner */}
        {downloadProgress &&
          downloadProgress.repoId === summary.id &&
          ['downloading', 'verifying', 'paused', 'completed', 'error'].includes(
            downloadProgress.status,
          ) && (
            <div
              data-testid="hf-download-progress"
              className="space-y-2 rounded-xl border border-indigo-500/30 bg-indigo-500/5 p-3"
            >
              <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-2 font-medium text-zinc-800 dark:text-zinc-100">
                  {downloadProgress.status === 'verifying' ? (
                    <span>{t('hub.verifyingSha')}</span>
                  ) : downloadProgress.status === 'paused' ? (
                    <span className="text-amber-600 dark:text-amber-300">
                      {t('hub.downloadPaused')}
                    </span>
                  ) : downloadProgress.status === 'completed' ? (
                    <span className="inline-flex items-center gap-1 text-emerald-600 dark:text-emerald-300">
                      <ShieldCheck className="h-3.5 w-3.5" />
                      {t('hub.downloadCompleted')}
                    </span>
                  ) : downloadProgress.status === 'error' ? (
                    <span className="text-rose-600 dark:text-rose-300">
                      {downloadProgress.error}
                    </span>
                  ) : (
                    <span className="truncate font-mono">{downloadProgress.filename}</span>
                  )}
                  {downloadProgress.totalParts > 1 && (
                    <span className="rounded-full bg-indigo-500/15 px-2 py-0.5 text-[11px] text-indigo-700 dark:text-indigo-300">
                      {t('hub.partProgress', {
                        current: downloadProgress.currentPart,
                        total: downloadProgress.totalParts,
                      })}
                    </span>
                  )}
                </div>

                <div className="flex items-center gap-2 font-mono text-[11px] text-zinc-600 dark:text-zinc-300">
                  <span>
                    {formatBytes(downloadProgress.downloadedBytes)}
                    {downloadProgress.totalBytes
                      ? ` / ${formatBytes(downloadProgress.totalBytes)}`
                      : ''}
                  </span>
                  {downloadProgress.speedBytesPerSec && downloadProgress.speedBytesPerSec > 0 && (
                    <span>
                      {t('binary.progress.speed', {
                        speed: (downloadProgress.speedBytesPerSec / (1024 * 1024)).toFixed(1),
                      })}
                    </span>
                  )}
                  <span className="font-semibold">{downloadProgress.percent.toFixed(1)}%</span>
                </div>
              </div>

              <div
                role="progressbar"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={Math.round(downloadProgress.percent)}
                className="h-2 w-full overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800"
              >
                <div
                  className={`h-full transition-all duration-300 ${
                    downloadProgress.status === 'error'
                      ? 'bg-rose-500'
                      : downloadProgress.status === 'completed'
                        ? 'bg-emerald-500'
                        : downloadProgress.status === 'paused'
                          ? 'bg-amber-500'
                          : 'bg-indigo-500'
                  }`}
                  style={{ width: `${Math.min(100, Math.max(2, downloadProgress.percent))}%` }}
                />
              </div>
            </div>
          )}
      </div>

      {/* Metadata Stats Pills */}
      <div className="flex flex-wrap items-center gap-2 text-xs text-zinc-600 dark:text-zinc-300">
        {summary.lastModified && (
          <span className="inline-flex items-center gap-1 rounded-full border border-zinc-200 bg-zinc-50 px-2.5 py-1 dark:border-zinc-800 dark:bg-zinc-900">
            <Clock className="h-3.5 w-3.5 text-zinc-400" />
            {formatRelativeTime(summary.lastModified)}
          </span>
        )}
        {summary.createdAt && (
          <span className="inline-flex items-center gap-1 rounded-full border border-zinc-200 bg-zinc-50 px-2.5 py-1 dark:border-zinc-800 dark:bg-zinc-900">
            <Calendar className="h-3.5 w-3.5 text-zinc-400" />
            {formatMonthYear(summary.createdAt, i18n.language)}
          </span>
        )}
        <span className="inline-flex items-center gap-1 rounded-full border border-zinc-200 bg-zinc-50 px-2.5 py-1 dark:border-zinc-800 dark:bg-zinc-900">
          <Download className="h-3.5 w-3.5 text-zinc-400" />
          {formatCompactCount(summary.downloads)}
        </span>
        <span className="inline-flex items-center gap-1 rounded-full border border-zinc-200 bg-zinc-50 px-2.5 py-1 dark:border-zinc-800 dark:bg-zinc-900">
          <Heart className="h-3.5 w-3.5 text-zinc-400" />
          {formatCompactCount(summary.likes)}
        </span>
        {summary.paramsBillions && (
          <span className="inline-flex items-center gap-1 rounded-full border border-zinc-200 bg-zinc-50 px-2.5 py-1 font-mono dark:border-zinc-800 dark:bg-zinc-900">
            <Cpu className="h-3.5 w-3.5 text-zinc-400" />
            {t('hub.paramsLabel', { value: summary.paramsBillions })}
          </span>
        )}
        {summary.license && (
          <span className="inline-flex items-center gap-1 rounded-full border border-zinc-200 bg-zinc-50 px-2.5 py-1 dark:border-zinc-800 dark:bg-zinc-900">
            <Scale className="h-3.5 w-3.5 text-zinc-400" />
            {summary.license}
          </span>
        )}
      </div>

      {/* Model Card (README) */}
      <div className="border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <div className="mb-3 text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
          {t('hub.modelCardTitle')}
        </div>
        {readmeMarkdown.trim() ? (
          <SimpleMarkdownView markdown={readmeMarkdown} />
        ) : (
          <p className="text-sm text-zinc-500 dark:text-zinc-400">{t('hub.emptyReadme')}</p>
        )}
      </div>
    </div>
  );
}

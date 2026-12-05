import { useState } from 'react';
import {
  AlertCircle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Loader2,
  Wrench,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ChatToolCall } from '@myagent/shared';

interface ToolCallCardProps {
  toolCall: ChatToolCall;
}

function formatJsonPretty(raw: string): string {
  try {
    return JSON.stringify(JSON.parse(raw), null, 2);
  } catch {
    return raw;
  }
}

export function ToolCallCard({ toolCall }: ToolCallCardProps) {
  const { t } = useTranslation('chats');
  const [expanded, setExpanded] = useState(toolCall.status === 'error');

  const statusTone =
    toolCall.status === 'completed'
      ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300'
      : toolCall.status === 'error'
        ? 'border-rose-500/30 bg-rose-500/10 text-rose-700 dark:text-rose-300'
        : toolCall.status === 'running'
          ? 'border-sky-500/30 bg-sky-500/10 text-sky-700 dark:text-sky-300'
          : 'border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300';

  const statusLabel =
    toolCall.status === 'completed'
      ? t('toolCall.status.completed')
      : toolCall.status === 'error'
        ? t('toolCall.status.error')
        : toolCall.status === 'running'
          ? t('toolCall.status.running')
          : t('toolCall.status.pending');

  return (
    <div
      data-testid={`tool-call-card-${toolCall.name}`}
      className="my-2 overflow-hidden rounded-xl border border-zinc-200 bg-zinc-50/80 dark:border-zinc-700/80 dark:bg-zinc-900/70"
    >
      <button
        type="button"
        onClick={() => setExpanded((v) => !v)}
        aria-expanded={expanded}
        data-testid={`tool-call-toggle-${toolCall.name}`}
        className="flex w-full items-center justify-between gap-2 px-3 py-2 text-left text-xs transition-colors hover:bg-zinc-100 dark:hover:bg-zinc-800/80"
      >
        <div className="flex min-w-0 items-center gap-2">
          <Wrench className="h-3.5 w-3.5 shrink-0 text-sky-500" />
          <span className="truncate font-mono font-semibold text-zinc-900 dark:text-zinc-100">
            {toolCall.name}
          </span>
          <span
            className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-medium ${statusTone}`}
          >
            {toolCall.status === 'completed' ? (
              <CheckCircle2 className="h-3 w-3" />
            ) : toolCall.status === 'error' ? (
              <AlertCircle className="h-3 w-3" />
            ) : toolCall.status === 'running' ? (
              <Loader2 className="h-3 w-3 animate-spin" />
            ) : (
              <Clock className="h-3 w-3" />
            )}
            {statusLabel}
          </span>
          {toolCall.durationMs !== null && (
            <span className="font-mono text-[10px] text-zinc-500 dark:text-zinc-400">
              {t('toolCall.durationMs', { ms: toolCall.durationMs })}
            </span>
          )}
        </div>
        {expanded ? (
          <ChevronDown className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
        ) : (
          <ChevronRight className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
        )}
      </button>

      {expanded && (
        <div className="space-y-2.5 border-t border-zinc-200 p-3 dark:border-zinc-800">
          <div>
            <div className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
              {t('toolCall.argumentsLabel')}
            </div>
            <pre className="max-h-48 overflow-auto rounded-lg bg-zinc-950 p-2.5 font-mono text-[11px] text-zinc-200">
              {formatJsonPretty(toolCall.argumentsJson)}
            </pre>
          </div>
          {toolCall.result !== null && (
            <div>
              <div className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                {t('toolCall.resultLabel')}
              </div>
              <pre className="max-h-48 overflow-auto rounded-lg bg-zinc-950 p-2.5 font-mono text-[11px] text-emerald-300">
                {toolCall.result}
              </pre>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

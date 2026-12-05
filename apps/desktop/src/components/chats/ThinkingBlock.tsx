import { useState } from 'react';
import { Brain, ChevronDown, ChevronRight } from 'lucide-react';
import { useTranslation } from 'react-i18next';

interface ThinkingBlockProps {
  reasoning: string;
  isStreaming?: boolean;
}

export function ThinkingBlock({ reasoning, isStreaming = false }: ThinkingBlockProps) {
  const { t } = useTranslation('chats');
  const [expanded, setExpanded] = useState(isStreaming);

  const wordCount = reasoning
    .trim()
    .split(/\s+/)
    .filter((w) => w.length > 0).length;

  return (
    <div
      data-testid="thinking-block"
      className="my-2 overflow-hidden rounded-xl border border-violet-500/30 bg-violet-500/5 dark:border-violet-500/30 dark:bg-violet-950/20"
    >
      <button
        type="button"
        onClick={() => setExpanded((v) => !v)}
        aria-expanded={expanded}
        data-testid="thinking-block-toggle"
        className="flex w-full items-center justify-between gap-2 px-3 py-2 text-left text-xs font-medium text-violet-700 transition-colors hover:bg-violet-500/10 dark:text-violet-300"
      >
        <span className="flex items-center gap-2">
          <Brain className={`h-3.5 w-3.5 shrink-0 ${isStreaming ? 'animate-pulse' : ''}`} />
          <span>{isStreaming ? t('thinking.streamingLabel') : t('thinking.label')}</span>
          <span className="rounded-full bg-violet-500/15 px-2 py-0.5 text-[10px] font-mono text-violet-700 dark:text-violet-300">
            {t('thinking.wordsCount', { count: wordCount })}
          </span>
        </span>
        {expanded ? (
          <ChevronDown className="h-3.5 w-3.5 shrink-0" />
        ) : (
          <ChevronRight className="h-3.5 w-3.5 shrink-0" />
        )}
      </button>

      {expanded && (
        <div
          data-testid="thinking-block-body"
          className="border-t border-violet-500/20 px-3.5 py-2.5 font-mono text-xs leading-relaxed whitespace-pre-wrap text-zinc-700 dark:text-zinc-300"
        >
          {reasoning}
        </div>
      )}
    </div>
  );
}

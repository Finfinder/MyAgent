import { useEffect, useId, useMemo, useState } from 'react';
import hljs from 'highlight.js';
import katex from 'katex';
import { Check, Copy, GitBranch } from 'lucide-react';
import { useTranslation } from 'react-i18next';

interface MessageRendererProps {
  content: string;
}

type BlockNode =
  | { kind: 'code'; language: string; code: string }
  | { kind: 'mermaid'; code: string }
  | { kind: 'math_display'; tex: string }
  | { kind: 'markdown'; text: string };

let mermaidInitialized = false;

function MermaidBlock({ code }: { code: string }) {
  const { t } = useTranslation('chats');
  const uniqueId = useId().replace(/:/g, '');
  const [svg, setSvg] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let active = true;
    const render = async () => {
      try {
        const mod = await import('mermaid');
        const mermaid = mod.default;
        if (!mermaidInitialized) {
          mermaid.initialize({
            startOnLoad: false,
            theme: document.documentElement.classList.contains('dark') ? 'dark' : 'default',
            securityLevel: 'strict',
          });
          mermaidInitialized = true;
        }
        const { svg: renderedSvg } = await mermaid.render(`mmd_${uniqueId}`, code.trim());
        if (active) {
          setSvg(renderedSvg);
          setFailed(false);
        }
      } catch {
        if (active) {
          setFailed(true);
        }
      }
    };
    void render();
    return () => {
      active = false;
    };
  }, [code, uniqueId]);

  return (
    <div
      data-testid="mermaid-diagram"
      className="my-3 overflow-hidden rounded-xl border border-zinc-200 bg-zinc-50 dark:border-zinc-700/80 dark:bg-zinc-900/90"
    >
      <div className="flex items-center gap-1.5 border-b border-zinc-200 px-3 py-1.5 text-[11px] font-medium text-zinc-500 dark:border-zinc-800 dark:text-zinc-400">
        <GitBranch className="h-3.5 w-3.5 text-indigo-500" />
        <span>{t('renderer.mermaidLabel')}</span>
      </div>
      {svg && !failed ? (
        <div
          className="flex justify-center overflow-x-auto p-4 [&_svg]:max-w-full"
          dangerouslySetInnerHTML={{ __html: svg }}
        />
      ) : (
        <div className="space-y-1.5 p-3">
          {failed && (
            <div className="text-[11px] text-amber-600 dark:text-amber-400">
              {t('renderer.mermaidError')}
            </div>
          )}
          <pre className="overflow-x-auto font-mono text-xs text-zinc-700 dark:text-zinc-300">
            {code}
          </pre>
        </div>
      )}
    </div>
  );
}

function CodeBlock({ language, code }: { language: string; code: string }) {
  const { t } = useTranslation('chats');
  const [copied, setCopied] = useState(false);

  const highlightedHtml = useMemo(() => {
    try {
      if (language && hljs.getLanguage(language)) {
        return hljs.highlight(code, { language }).value;
      }
      return hljs.highlightAuto(code).value;
    } catch {
      return code.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
    }
  }, [language, code]);

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(code);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard unavailable
    }
  };

  return (
    <div
      data-testid="code-block"
      className="my-3 overflow-hidden rounded-xl border border-zinc-800 bg-[#0d1117] text-zinc-100"
    >
      <div className="flex items-center justify-between border-b border-zinc-800 bg-zinc-900/90 px-3 py-1.5 text-[11px] text-zinc-400">
        <span className="font-mono uppercase">{language || 'text'}</span>
        <button
          type="button"
          onClick={() => void handleCopy()}
          className="inline-flex items-center gap-1 rounded-md px-2 py-0.5 text-[11px] text-zinc-300 transition-colors hover:bg-zinc-800 hover:text-white"
        >
          {copied ? (
            <>
              <Check className="h-3 w-3 text-emerald-400" />
              <span>{t('renderer.codeCopied')}</span>
            </>
          ) : (
            <>
              <Copy className="h-3 w-3" />
              <span>{t('renderer.copyCode')}</span>
            </>
          )}
        </button>
      </div>
      <pre className="overflow-x-auto p-3.5 text-xs leading-relaxed">
        <code className="hljs font-mono" dangerouslySetInnerHTML={{ __html: highlightedHtml }} />
      </pre>
    </div>
  );
}

function MathDisplayBlock({ tex }: { tex: string }) {
  const html = useMemo(() => {
    try {
      return katex.renderToString(tex.trim(), {
        displayMode: true,
        throwOnError: false,
        strict: 'ignore',
      });
    } catch {
      return tex;
    }
  }, [tex]);

  return (
    <div
      data-testid="katex-block"
      className="my-3 overflow-x-auto rounded-xl border border-zinc-200/70 bg-zinc-50/70 px-4 py-3 text-center dark:border-zinc-800 dark:bg-zinc-900/40"
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}

function InlineRichText({ text }: { text: string }) {
  // Parse inline code, inline KaTeX ($...$ or \(...\)), markdown links, bold, and italic
  const tokenRe =
    /(`[^`\n]+`|\$(?!\s)([^$\n]+?)(?<!\s)\$|\\\(([^)\n]+?)\\\)|\[[^\]]+\]\(https?:\/\/[^)]+\)|\*\*[^*]+\*\*|\*[^*\n]+\*)/g;

  const nodes: React.ReactNode[] = [];
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  let keyIdx = 0;

  while ((match = tokenRe.exec(text)) !== null) {
    if (match.index > lastIndex) {
      nodes.push(<span key={keyIdx++}>{text.slice(lastIndex, match.index)}</span>);
    }
    const token = match[0];

    if (token.startsWith('`') && token.endsWith('`')) {
      nodes.push(
        <code
          key={keyIdx++}
          className="rounded-md bg-zinc-200/80 px-1.5 py-0.5 font-mono text-[0.85em] text-indigo-700 dark:bg-zinc-800 dark:text-indigo-300"
        >
          {token.slice(1, -1)}
        </code>,
      );
    } else if (
      (token.startsWith('$') && token.endsWith('$')) ||
      (token.startsWith('\\(') && token.endsWith('\\)'))
    ) {
      const expr = token.startsWith('$') ? token.slice(1, -1) : token.slice(2, -2);
      const html = katex.renderToString(expr, {
        displayMode: false,
        throwOnError: false,
        strict: 'ignore',
      });
      nodes.push(
        <span
          key={keyIdx++}
          data-testid="katex-inline"
          dangerouslySetInnerHTML={{ __html: html }}
        />,
      );
    } else if (token.startsWith('[')) {
      const lm = /^\[([^\]]+)\]\((https?:\/\/[^)]+)\)$/.exec(token);
      if (lm) {
        nodes.push(
          <a
            key={keyIdx++}
            href={lm[2]}
            target="_blank"
            rel="noreferrer"
            className="font-medium text-indigo-600 underline decoration-indigo-500/40 underline-offset-2 hover:text-indigo-500 dark:text-indigo-400"
          >
            {lm[1]}
          </a>,
        );
      } else {
        nodes.push(<span key={keyIdx++}>{token}</span>);
      }
    } else if (token.startsWith('**') && token.endsWith('**')) {
      nodes.push(
        <strong key={keyIdx++} className="font-semibold text-zinc-900 dark:text-white">
          {token.slice(2, -2)}
        </strong>,
      );
    } else if (token.startsWith('*') && token.endsWith('*')) {
      nodes.push(
        <em key={keyIdx++} className="italic">
          {token.slice(1, -1)}
        </em>,
      );
    } else {
      nodes.push(<span key={keyIdx++}>{token}</span>);
    }

    lastIndex = tokenRe.lastIndex;
  }

  if (lastIndex < text.length) {
    nodes.push(<span key={keyIdx++}>{text.slice(lastIndex)}</span>);
  }

  return <>{nodes}</>;
}

function MarkdownSegment({ text }: { text: string }) {
  const lines = text.split('\n');
  const elements: React.ReactNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const rawLine = lines[i] ?? '';
    const trimmed = rawLine.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    // Markdown table
    if (
      trimmed.startsWith('|') &&
      i + 1 < lines.length &&
      /^\|?[\s:-]+\|/.test((lines[i + 1] ?? '').trim())
    ) {
      const headerCells = trimmed
        .split('|')
        .map((c) => c.trim())
        .filter((c) => c.length > 0);
      i += 2;
      const bodyRows: string[][] = [];
      while (i < lines.length && (lines[i] ?? '').trim().startsWith('|')) {
        const rowCells = (lines[i] ?? '')
          .trim()
          .split('|')
          .map((c) => c.trim())
          .filter((c) => c.length > 0);
        bodyRows.push(rowCells);
        i += 1;
      }
      elements.push(
        <div key={`tbl-${i}`} className="my-2 overflow-x-auto">
          <table className="w-full border-collapse text-left text-xs">
            <thead>
              <tr className="border-b border-zinc-300 dark:border-zinc-700">
                {headerCells.map((cell, ci) => (
                  <th
                    key={ci}
                    className="px-2.5 py-1.5 font-semibold text-zinc-900 dark:text-white"
                  >
                    <InlineRichText text={cell} />
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {bodyRows.map((row, ri) => (
                <tr key={ri} className="border-b border-zinc-200/70 dark:border-zinc-800">
                  {row.map((cell, ci) => (
                    <td key={ci} className="px-2.5 py-1.5 text-zinc-700 dark:text-zinc-300">
                      <InlineRichText text={cell} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>,
      );
      continue;
    }

    if (trimmed.startsWith('#### ')) {
      elements.push(
        <h4 key={i} className="pt-2 text-sm font-semibold text-zinc-900 dark:text-white">
          <InlineRichText text={trimmed.slice(5)} />
        </h4>,
      );
      i += 1;
      continue;
    }
    if (trimmed.startsWith('### ')) {
      elements.push(
        <h3 key={i} className="pt-2 text-sm font-semibold text-zinc-900 dark:text-white">
          <InlineRichText text={trimmed.slice(4)} />
        </h3>,
      );
      i += 1;
      continue;
    }
    if (trimmed.startsWith('## ')) {
      elements.push(
        <h2 key={i} className="pt-2.5 text-base font-semibold text-zinc-900 dark:text-white">
          <InlineRichText text={trimmed.slice(3)} />
        </h2>,
      );
      i += 1;
      continue;
    }
    if (trimmed.startsWith('# ')) {
      elements.push(
        <h1 key={i} className="pt-2 text-lg font-semibold text-zinc-900 dark:text-white">
          <InlineRichText text={trimmed.slice(2)} />
        </h1>,
      );
      i += 1;
      continue;
    }
    if (trimmed.startsWith('> ')) {
      elements.push(
        <blockquote
          key={i}
          className="my-1.5 border-l-2 border-indigo-500/60 pl-3 text-zinc-600 italic dark:text-zinc-300"
        >
          <InlineRichText text={trimmed.slice(2)} />
        </blockquote>,
      );
      i += 1;
      continue;
    }
    if (/^[-*+]\s+/.test(trimmed)) {
      elements.push(
        <div key={i} className="flex gap-2 pl-1">
          <span className="text-indigo-500">•</span>
          <span className="min-w-0 flex-1 break-words">
            <InlineRichText text={trimmed.replace(/^[-*+]\s+/, '')} />
          </span>
        </div>,
      );
      i += 1;
      continue;
    }
    const orderedMatch = /^(\d+)\.\s+(.*)$/.exec(trimmed);
    if (orderedMatch) {
      elements.push(
        <div key={i} className="flex gap-2 pl-1">
          <span className="font-mono text-xs text-indigo-500">{orderedMatch[1]}.</span>
          <span className="min-w-0 flex-1 break-words">
            <InlineRichText text={orderedMatch[2] ?? ''} />
          </span>
        </div>,
      );
      i += 1;
      continue;
    }
    if (trimmed === '---' || trimmed === '***') {
      elements.push(<hr key={i} className="my-2 border-zinc-200 dark:border-zinc-800" />);
      i += 1;
      continue;
    }

    elements.push(
      <p key={i} className="break-words leading-relaxed">
        <InlineRichText text={rawLine} />
      </p>,
    );
    i += 1;
  }

  return <div className="space-y-1.5">{elements}</div>;
}

function parseTopLevelBlocks(source: string): BlockNode[] {
  const blocks: BlockNode[] = [];
  const blockRe = /```([a-zA-Z0-9_-]*)\r?\n([\s\S]*?)```|\$\$([\s\S]*?)\$\$|\\\[([\s\S]*?)\\\]/g;
  let lastIdx = 0;
  let match: RegExpExecArray | null;

  while ((match = blockRe.exec(source)) !== null) {
    if (match.index > lastIdx) {
      blocks.push({ kind: 'markdown', text: source.slice(lastIdx, match.index) });
    }
    if (match[2] !== undefined) {
      const lang = (match[1] ?? '').trim().toLowerCase();
      const code = match[2].replace(/\r?\n$/, '');
      if (lang === 'mermaid') {
        blocks.push({ kind: 'mermaid', code });
      } else {
        blocks.push({ kind: 'code', language: lang, code });
      }
    } else if (match[3] !== undefined || match[4] !== undefined) {
      blocks.push({ kind: 'math_display', tex: (match[3] ?? match[4] ?? '').trim() });
    }
    lastIdx = blockRe.lastIndex;
  }

  if (lastIdx < source.length) {
    blocks.push({ kind: 'markdown', text: source.slice(lastIdx) });
  }
  return blocks;
}

export function MessageRenderer({ content }: MessageRendererProps) {
  const blocks = useMemo(() => parseTopLevelBlocks(content), [content]);

  return (
    <div className="text-sm text-zinc-800 dark:text-zinc-200">
      {blocks.map((block, idx) => {
        if (block.kind === 'mermaid') {
          return <MermaidBlock key={idx} code={block.code} />;
        }
        if (block.kind === 'code') {
          return <CodeBlock key={idx} language={block.language} code={block.code} />;
        }
        if (block.kind === 'math_display') {
          return <MathDisplayBlock key={idx} tex={block.tex} />;
        }
        return <MarkdownSegment key={idx} text={block.text} />;
      })}
    </div>
  );
}

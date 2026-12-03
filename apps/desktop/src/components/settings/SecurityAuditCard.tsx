import { invoke } from '@tauri-apps/api/core';
import { RefreshCw, ShieldAlert, ShieldCheck } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  AuditLogEntrySchema,
  ScrubResultSchema,
  type AuditLogEntry,
  type ScrubResult,
} from '@myagent/shared';

interface SecurityAuditCardProps {
  refreshSignal: number;
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function SecurityAuditCard({ refreshSignal }: SecurityAuditCardProps) {
  const { t } = useTranslation('settings');
  const [logs, setLogs] = useState<AuditLogEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const [sampleText, setSampleText] = useState('');
  const [scrubResult, setScrubResult] = useState<ScrubResult | null>(null);
  const [scrubbing, setScrubbing] = useState(false);

  const loadLogs = useCallback(async () => {
    if (!isTauriRuntime()) {
      return;
    }
    setLoading(true);
    setErrorMessage(null);
    try {
      const raw = await invoke<AuditLogEntry[]>('list_audit_logs', { limit: 25 });
      setLogs(raw.map((row) => AuditLogEntrySchema.parse(row)));
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadLogs();
  }, [loadLogs, refreshSignal]);

  const handleScrubTest = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!isTauriRuntime() || !sampleText) {
      return;
    }
    setScrubbing(true);
    setErrorMessage(null);
    try {
      const raw = await invoke<ScrubResult>('scrub_text', {
        text: sampleText,
        channel: 'llm_prompt',
      });
      setScrubResult(ScrubResultSchema.parse(raw));
      setSampleText('');
      await loadLogs();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setScrubbing(false);
    }
  };

  return (
    <section className="space-y-5 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="flex items-center gap-2 text-base font-medium text-zinc-900 dark:text-white">
            <ShieldAlert className="h-4 w-4 text-indigo-500" />
            {t('securityAudit.sectionTitle')}
          </h2>
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
            {t('securityAudit.sectionDescription')}
          </p>
        </div>
        <span className="inline-flex items-center gap-1 rounded-full border border-emerald-400/50 bg-emerald-50 px-2.5 py-0.5 text-xs font-medium text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300">
          <ShieldCheck className="h-3 w-3" />
          {t('securityAudit.policyActiveBadge')}
        </span>
      </div>

      {errorMessage && (
        <div className="rounded-lg border border-red-300 bg-red-50 p-2.5 text-xs text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300">
          {errorMessage}
        </div>
      )}

      {/* Interactive Secret Scrubber Verification */}
      <form
        onSubmit={(e) => void handleScrubTest(e)}
        className="space-y-2.5 rounded-lg border border-zinc-200 bg-zinc-50/70 p-3 dark:border-zinc-800 dark:bg-zinc-900/40"
      >
        <label
          htmlFor="scrubber-test-input"
          className="block text-xs font-medium text-zinc-700 dark:text-zinc-300"
        >
          {t('securityAudit.scrubberTestLabel')}
        </label>
        <div className="flex flex-col gap-2 sm:flex-row">
          <input
            id="scrubber-test-input"
            type="text"
            autoComplete="off"
            disabled={scrubbing}
            value={sampleText}
            onChange={(e) => setSampleText(e.target.value)}
            placeholder={t('securityAudit.scrubberTestPlaceholder')}
            className="flex-1 rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
          />
          <button
            type="submit"
            disabled={scrubbing || !sampleText}
            className="rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
          >
            {t('securityAudit.scrubberTestButton')}
          </button>
        </div>
        {scrubResult && (
          <div className="space-y-1 rounded-md border border-zinc-200 bg-white p-2.5 text-xs dark:border-zinc-800 dark:bg-zinc-950">
            <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-zinc-500 dark:text-zinc-400">
              <span>
                {t('securityAudit.redactionsSummary', { count: scrubResult.redactionCount })}
              </span>
              {scrubResult.matchedCategories.length > 0 && (
                <span className="font-mono text-amber-600 dark:text-amber-400">
                  {scrubResult.matchedCategories.join(', ')}
                </span>
              )}
            </div>
            <div
              data-testid="scrubber-preview-output"
              className="break-all font-mono text-zinc-800 dark:text-zinc-200"
            >
              {scrubResult.scrubbedText}
            </div>
          </div>
        )}
      </form>

      {/* Immutable SQLite Audit Log */}
      <div className="space-y-2 border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <div className="flex items-center justify-between gap-2">
          <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
            {t('securityAudit.auditLogTitle')}
          </h3>
          <button
            type="button"
            disabled={loading}
            onClick={() => void loadLogs()}
            className="inline-flex items-center gap-1 rounded-md border border-zinc-300 bg-white px-2 py-1 text-[11px] text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-300 dark:hover:bg-zinc-800"
          >
            <RefreshCw className="h-3 w-3" />
            {t('securityAudit.refreshButton')}
          </button>
        </div>

        {logs.length === 0 ? (
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            {t('securityAudit.emptyAuditLogs')}
          </p>
        ) : (
          <div className="max-h-56 space-y-1.5 overflow-y-auto pr-1">
            {logs.map((entry) => (
              <div
                key={entry.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-zinc-200 bg-zinc-50/80 px-3 py-1.5 text-[11px] dark:border-zinc-800 dark:bg-zinc-900/50"
              >
                <div className="min-w-0 font-mono text-zinc-800 dark:text-zinc-200">
                  <span className="font-semibold text-indigo-600 dark:text-indigo-400">
                    {entry.action}
                  </span>
                  {entry.target ? ` · ${entry.target}` : ''}
                  {entry.details ? ` (${entry.details})` : ''}
                </div>
                <div className="flex items-center gap-2 font-mono text-[10px] text-zinc-500 dark:text-zinc-400">
                  <span
                    className={
                      entry.status === 'ok'
                        ? 'text-emerald-600 dark:text-emerald-400'
                        : 'text-amber-600 dark:text-amber-400'
                    }
                  >
                    {entry.status}
                  </span>
                  <span>{entry.createdAt}</span>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}

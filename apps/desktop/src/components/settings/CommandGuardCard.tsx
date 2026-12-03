import { invoke } from '@tauri-apps/api/core';
import { CheckCircle2, ShieldAlert, Terminal, XCircle } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  CommandSubmissionResultSchema,
  HitlApprovalRequestSchema,
  type CommandAssessment,
  type CommandDecision,
  type CommandRiskLevel,
  type CommandSubmissionResult,
  type HitlApprovalRequest,
  type ShellDialect,
} from '@myagent/shared';

interface CommandGuardCardProps {
  onGuardMutated?: () => void;
}

const DIALECTS: readonly ShellDialect[] = ['powershell', 'bash', 'cmd'];

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function riskBadgeClass(risk: CommandRiskLevel): string {
  switch (risk) {
    case 'read':
      return 'border-emerald-400/50 bg-emerald-50 text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300';
    case 'write':
      return 'border-sky-400/50 bg-sky-50 text-sky-700 dark:bg-sky-950/50 dark:text-sky-300';
    case 'network':
      return 'border-amber-400/50 bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300';
    case 'destructive':
      return 'border-red-400/60 bg-red-50 text-red-700 dark:bg-red-950/50 dark:text-red-300';
  }
}

function decisionBadgeClass(decision: CommandDecision): string {
  switch (decision) {
    case 'allow':
      return 'border-emerald-400/50 bg-emerald-50 text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300';
    case 'require_approval':
      return 'border-amber-400/60 bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300';
    case 'block':
      return 'border-red-400/60 bg-red-50 text-red-700 dark:bg-red-950/50 dark:text-red-300';
  }
}

export function CommandGuardCard({ onGuardMutated }: CommandGuardCardProps = {}) {
  const { t } = useTranslation('settings');
  const [approvals, setApprovals] = useState<HitlApprovalRequest[]>([]);
  const [dialect, setDialect] = useState<ShellDialect>('powershell');
  const [workingDir, setWorkingDir] = useState('');
  const [command, setCommand] = useState('');
  const [assessment, setAssessment] = useState<CommandAssessment | null>(null);
  const [busy, setBusy] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const refreshApprovals = useCallback(async () => {
    if (!isTauriRuntime()) {
      return;
    }
    try {
      const raw = await invoke<HitlApprovalRequest[]>('list_hitl_approvals', {
        statusFilter: null,
        limit: 25,
      });
      setApprovals(raw.map((item) => HitlApprovalRequestSchema.parse(item)));
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    void refreshApprovals();
  }, [refreshApprovals]);

  const handleSubmitCommand = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!isTauriRuntime() || !command.trim()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    try {
      const raw = await invoke<CommandSubmissionResult>('submit_shell_command', {
        dialect,
        command: command.trim(),
        workingDir: workingDir.trim() || null,
      });
      const parsed = CommandSubmissionResultSchema.parse(raw);
      setAssessment(parsed.assessment);
      setCommand('');
      await refreshApprovals();
      onGuardMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDecide = async (approvalId: string, approved: boolean) => {
    if (!isTauriRuntime()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke<HitlApprovalRequest>('decide_hitl_approval', {
        approvalId,
        approved,
        decisionNote: null,
      });
      await refreshApprovals();
      onGuardMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const pendingCount = approvals.filter((item) => item.status === 'pending').length;

  return (
    <section className="space-y-5 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="flex items-center gap-2 text-base font-medium text-zinc-900 dark:text-white">
            <Terminal className="h-4 w-4 text-violet-500" />
            {t('commandGuard.sectionTitle')}
          </h2>
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
            {t('commandGuard.sectionDescription')}
          </p>
        </div>
        <span className="inline-flex items-center gap-1 rounded-full border border-amber-400/50 bg-amber-50 px-2.5 py-0.5 text-xs font-medium text-amber-700 dark:bg-amber-950/50 dark:text-amber-300">
          <ShieldAlert className="h-3 w-3" />
          {t('commandGuard.pendingCount', { count: pendingCount })}
        </span>
      </div>

      {errorMessage && (
        <div className="rounded-lg border border-red-300 bg-red-50 p-2.5 text-xs text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300">
          {errorMessage}
        </div>
      )}

      {/* AST Command Guard Evaluator & HITL Submission */}
      <form
        onSubmit={(e) => void handleSubmitCommand(e)}
        className="space-y-3 rounded-lg border border-zinc-200 bg-zinc-50/70 p-3 dark:border-zinc-800 dark:bg-zinc-900/40"
      >
        <div className="grid gap-3 sm:grid-cols-3">
          <div>
            <label
              htmlFor="cmd-guard-dialect"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('commandGuard.dialectLabel')}
            </label>
            <select
              id="cmd-guard-dialect"
              disabled={busy}
              value={dialect}
              onChange={(e) => setDialect(e.target.value as ShellDialect)}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {DIALECTS.map((d) => (
                <option key={d} value={d}>
                  {t(`commandGuard.dialects.${d}`)}
                </option>
              ))}
            </select>
          </div>

          <div className="sm:col-span-2">
            <label
              htmlFor="cmd-guard-cwd"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('commandGuard.workingDirLabel')}
            </label>
            <input
              id="cmd-guard-cwd"
              type="text"
              disabled={busy}
              value={workingDir}
              onChange={(e) => setWorkingDir(e.target.value)}
              placeholder={t('commandGuard.workingDirPlaceholder')}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>
        </div>

        <div>
          <label
            htmlFor="cmd-guard-input"
            className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
          >
            {t('commandGuard.commandLabel')}
          </label>
          <div className="mt-1 flex flex-col gap-2 sm:flex-row">
            <input
              id="cmd-guard-input"
              type="text"
              autoComplete="off"
              disabled={busy}
              value={command}
              onChange={(e) => setCommand(e.target.value)}
              placeholder={t('commandGuard.commandPlaceholder')}
              className="flex-1 rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
            <button
              type="submit"
              disabled={busy || !command.trim()}
              className="rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
            >
              {t('commandGuard.evaluateButton')}
            </button>
          </div>
        </div>

        {assessment && (
          <div
            data-testid="command-guard-assessment"
            className="space-y-1.5 rounded-md border border-zinc-200 bg-white p-2.5 text-xs dark:border-zinc-800 dark:bg-zinc-950"
          >
            <div className="flex flex-wrap items-center gap-2">
              <span
                className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold ${riskBadgeClass(assessment.riskLevel)}`}
              >
                {t(`commandGuard.riskLevels.${assessment.riskLevel}`)}
              </span>
              <span
                className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold ${decisionBadgeClass(assessment.decision)}`}
              >
                {t(`commandGuard.decisions.${assessment.decision}`)}
              </span>
              {assessment.effectivePolicyTier && (
                <span className="rounded bg-zinc-100 px-1.5 py-0.5 font-mono text-[10px] text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300">
                  {t(`fsPolicies.tiers.${assessment.effectivePolicyTier}`)}
                </span>
              )}
            </div>
            <div className="break-all font-mono text-[11px] text-zinc-800 dark:text-zinc-200">
              {assessment.command}
            </div>
            {assessment.reasons.length > 0 && (
              <div className="font-mono text-[10px] text-zinc-500 dark:text-zinc-400">
                {assessment.reasons.join(' · ')}
              </div>
            )}
          </div>
        )}
      </form>

      {/* Human-in-the-Loop (HITL) Approval Queue */}
      <div className="space-y-2 border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
          {t('commandGuard.hitlQueueTitle')}
        </h3>
        {approvals.length === 0 ? (
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            {t('commandGuard.emptyHitlQueue')}
          </p>
        ) : (
          <div className="max-h-64 space-y-2 overflow-y-auto pr-1">
            {approvals.map((req) => (
              <div
                key={req.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-zinc-200 bg-zinc-50/80 px-3 py-2 text-xs dark:border-zinc-800 dark:bg-zinc-900/50"
              >
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span
                      className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold ${riskBadgeClass(req.riskLevel)}`}
                    >
                      {t(`commandGuard.riskLevels.${req.riskLevel}`)}
                    </span>
                    <span className="rounded bg-zinc-200 px-1.5 py-0.5 font-mono text-[10px] text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300">
                      {t(`commandGuard.dialects.${req.dialect}`)}
                    </span>
                    <span className="font-mono text-[10px] text-zinc-500 dark:text-zinc-400">
                      {t(`commandGuard.statuses.${req.status}`)}
                    </span>
                  </div>
                  <div className="break-all font-mono text-[11px] font-medium text-zinc-900 dark:text-zinc-100">
                    {req.command}
                  </div>
                  <div className="break-all font-mono text-[10px] text-zinc-600 dark:text-zinc-400">
                    {req.workingDir
                      ? t('commandGuard.hitlWorkingDir', { path: req.workingDir })
                      : t('commandGuard.hitlWorkingDirUnspecified')}
                  </div>
                  {req.reasons.length > 0 && (
                    <div className="font-mono text-[10px] text-zinc-500 dark:text-zinc-400">
                      {req.reasons.join(' · ')}
                    </div>
                  )}
                </div>

                {req.status === 'pending' && (
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      disabled={busy}
                      aria-label={t('commandGuard.approveAriaLabel', { command: req.command })}
                      onClick={() => void handleDecide(req.id, true)}
                      className="inline-flex items-center gap-1 rounded-md border border-emerald-400/60 bg-emerald-50 px-2.5 py-1 text-[11px] font-medium text-emerald-700 hover:bg-emerald-100 disabled:opacity-50 dark:bg-emerald-950/50 dark:text-emerald-300 dark:hover:bg-emerald-900/50"
                    >
                      <CheckCircle2 className="h-3.5 w-3.5" />
                      {t('commandGuard.approveButton')}
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      aria-label={t('commandGuard.rejectAriaLabel', { command: req.command })}
                      onClick={() => void handleDecide(req.id, false)}
                      className="inline-flex items-center gap-1 rounded-md border border-red-400/60 bg-red-50 px-2.5 py-1 text-[11px] font-medium text-red-700 hover:bg-red-100 disabled:opacity-50 dark:bg-red-950/50 dark:text-red-300 dark:hover:bg-red-900/50"
                    >
                      <XCircle className="h-3.5 w-3.5" />
                      {t('commandGuard.rejectButton')}
                    </button>
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}

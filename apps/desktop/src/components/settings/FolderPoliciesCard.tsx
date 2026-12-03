import { invoke } from '@tauri-apps/api/core';
import { FolderLock, History, Plus, RotateCcw, Shield, Trash2 } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  FsPolicyRuleSchema,
  NtfsAclStatusSchema,
  ShadowBackupEntrySchema,
  type FsAccessTier,
  type FsPolicyRule,
  type NtfsAclStatus,
  type ShadowBackupEntry,
} from '@myagent/shared';

interface FolderPoliciesCardProps {
  onPolicyMutated?: () => void;
}

const ACCESS_TIERS: readonly FsAccessTier[] = ['ro', 'rw_no_delete', 'full'];

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function tierBadgeClass(tier: FsAccessTier): string {
  switch (tier) {
    case 'ro':
      return 'border-sky-400/50 bg-sky-50 text-sky-700 dark:bg-sky-950/50 dark:text-sky-300';
    case 'rw_no_delete':
      return 'border-amber-400/50 bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300';
    case 'full':
      return 'border-rose-400/50 bg-rose-50 text-rose-700 dark:bg-rose-950/50 dark:text-rose-300';
  }
}

export function FolderPoliciesCard({ onPolicyMutated }: FolderPoliciesCardProps = {}) {
  const { t } = useTranslation('settings');
  const [policies, setPolicies] = useState<FsPolicyRule[]>([]);
  const [backups, setBackups] = useState<ShadowBackupEntry[]>([]);
  const [aclStatuses, setAclStatuses] = useState<Record<string, NtfsAclStatus>>({});
  const [busy, setBusy] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [restoredNoticeId, setRestoredNoticeId] = useState<string | null>(null);

  const [rootPath, setRootPath] = useState('');
  const [tier, setTier] = useState<FsAccessTier>('rw_no_delete');
  const [label, setLabel] = useState('');
  const [softDelete, setSoftDelete] = useState(true);

  const refreshData = useCallback(async () => {
    if (!isTauriRuntime()) {
      return;
    }
    try {
      const [rawPolicies, rawBackups] = await Promise.all([
        invoke<FsPolicyRule[]>('list_fs_policies'),
        invoke<ShadowBackupEntry[]>('list_shadow_backups', { limit: 25 }),
      ]);
      const parsedPolicies = rawPolicies.map((item) => FsPolicyRuleSchema.parse(item));
      setPolicies(parsedPolicies);
      setBackups(rawBackups.map((item) => ShadowBackupEntrySchema.parse(item)));

      const aclEntries = await Promise.all(
        parsedPolicies.map(async (p) => {
          try {
            const rawAcl = await invoke<NtfsAclStatus>('get_fs_policy_ntfs_deny_delete', {
              policyId: p.id,
            });
            return [p.id, NtfsAclStatusSchema.parse(rawAcl)] as const;
          } catch {
            return null;
          }
        }),
      );
      const nextAcls: Record<string, NtfsAclStatus> = {};
      for (const pair of aclEntries) {
        if (pair) {
          nextAcls[pair[0]] = pair[1];
        }
      }
      setAclStatuses(nextAcls);
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    void refreshData();
  }, [refreshData]);

  const handleAddPolicy = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!isTauriRuntime() || !rootPath.trim()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke<FsPolicyRule>('upsert_fs_policy', {
        rootPath: rootPath.trim(),
        tier,
        softDelete,
        label: label.trim() || null,
      });
      setRootPath('');
      setLabel('');
      await refreshData();
      onPolicyMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleChangePolicyTier = async (policy: FsPolicyRule, nextTier: FsAccessTier) => {
    if (!isTauriRuntime() || nextTier === policy.tier) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke<FsPolicyRule>('upsert_fs_policy', {
        rootPath: policy.rootPath,
        tier: nextTier,
        softDelete: policy.softDelete,
        label: policy.label,
      });
      await refreshData();
      onPolicyMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeletePolicy = async (id: string) => {
    if (!isTauriRuntime()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke('delete_fs_policy', { id });
      await refreshData();
      onPolicyMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleToggleNtfsAcl = async (policy: FsPolicyRule) => {
    if (!isTauriRuntime()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    try {
      const current = aclStatuses[policy.id]?.denyDeleteActive ?? false;
      const raw = await invoke<NtfsAclStatus>('set_fs_policy_ntfs_deny_delete', {
        policyId: policy.id,
        enabled: !current,
      });
      const parsed = NtfsAclStatusSchema.parse(raw);
      setAclStatuses((prev) => ({ ...prev, [policy.id]: parsed }));
      onPolicyMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRestoreBackup = async (backupId: string) => {
    if (!isTauriRuntime()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    setRestoredNoticeId(null);
    try {
      await invoke<ShadowBackupEntry>('restore_shadow_backup', { backupId });
      setRestoredNoticeId(backupId);
      await refreshData();
      onPolicyMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="space-y-5 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
      <div>
        <h2 className="flex items-center gap-2 text-base font-medium text-zinc-900 dark:text-white">
          <FolderLock className="h-4 w-4 text-amber-500" />
          {t('fsPolicies.sectionTitle')}
        </h2>
        <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
          {t('fsPolicies.sectionDescription')}
        </p>
      </div>

      {errorMessage && (
        <div className="rounded-lg border border-red-300 bg-red-50 p-2.5 text-xs text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300">
          {errorMessage}
        </div>
      )}

      {/* Add / Update Policy Form */}
      <form
        onSubmit={(e) => void handleAddPolicy(e)}
        className="space-y-3 rounded-lg border border-zinc-200 bg-zinc-50/70 p-3 dark:border-zinc-800 dark:bg-zinc-900/40"
      >
        <div className="grid gap-3 sm:grid-cols-3">
          <div className="sm:col-span-2">
            <label
              htmlFor="fs-policy-path"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('fsPolicies.pathLabel')}
            </label>
            <input
              id="fs-policy-path"
              type="text"
              required
              disabled={busy}
              value={rootPath}
              onChange={(e) => setRootPath(e.target.value)}
              placeholder={t('fsPolicies.pathPlaceholder')}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          <div>
            <label
              htmlFor="fs-policy-tier"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('fsPolicies.tierLabel')}
            </label>
            <select
              id="fs-policy-tier"
              disabled={busy}
              value={tier}
              onChange={(e) => setTier(e.target.value as FsAccessTier)}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {ACCESS_TIERS.map((option) => (
                <option key={option} value={option}>
                  {t(`fsPolicies.tiers.${option}`)}
                </option>
              ))}
            </select>
          </div>
        </div>

        <div className="flex flex-wrap items-end justify-between gap-3">
          <div className="min-w-[200px] flex-1">
            <label
              htmlFor="fs-policy-label"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('fsPolicies.labelInput')}
            </label>
            <input
              id="fs-policy-label"
              type="text"
              disabled={busy}
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              placeholder={t('fsPolicies.labelPlaceholder')}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          {tier === 'full' && (
            <label className="inline-flex items-center gap-2 pb-1.5 text-xs text-zinc-700 dark:text-zinc-300">
              <input
                type="checkbox"
                disabled={busy}
                checked={softDelete}
                onChange={(e) => setSoftDelete(e.target.checked)}
                className="rounded border-zinc-300 dark:border-zinc-700"
              />
              {t('fsPolicies.softDeleteLabel')}
            </label>
          )}

          <button
            type="submit"
            disabled={busy || !rootPath.trim()}
            className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
          >
            <Plus className="h-3.5 w-3.5" />
            {t('fsPolicies.addButton')}
          </button>
        </div>
      </form>

      {/* Active Policy Rules */}
      <div className="space-y-2 border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
          {t('fsPolicies.activePoliciesTitle')}
        </h3>
        {policies.length === 0 ? (
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            {t('fsPolicies.emptyPolicies')}
          </p>
        ) : (
          <div className="space-y-2">
            {policies.map((policy) => (
              <div
                key={policy.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-zinc-200 bg-zinc-50/80 px-3 py-2 text-xs dark:border-zinc-800 dark:bg-zinc-900/50"
              >
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <span
                      className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold ${tierBadgeClass(policy.tier)}`}
                    >
                      {t(`fsPolicies.tiers.${policy.tier}`)}
                    </span>
                    {policy.label && (
                      <span className="font-medium text-zinc-900 dark:text-zinc-100">
                        {policy.label}
                      </span>
                    )}
                  </div>
                  <div className="mt-0.5 break-all font-mono text-[11px] text-zinc-600 dark:text-zinc-400">
                    {policy.rootPath}
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  {(policy.tier !== 'full' || aclStatuses[policy.id]?.denyDeleteActive) && (
                    <button
                      type="button"
                      disabled={busy}
                      aria-pressed={aclStatuses[policy.id]?.denyDeleteActive ?? false}
                      aria-label={t('fsPolicies.ntfsAclToggleLabel', { path: policy.rootPath })}
                      onClick={() => void handleToggleNtfsAcl(policy)}
                      className={`inline-flex items-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium transition-colors disabled:opacity-50 ${
                        aclStatuses[policy.id]?.denyDeleteActive
                          ? 'border-emerald-500/60 bg-emerald-50 text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300'
                          : 'border-zinc-300 bg-white text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-300 dark:hover:bg-zinc-800'
                      }`}
                    >
                      <Shield className="h-3 w-3" />
                      {aclStatuses[policy.id]?.denyDeleteActive
                        ? t('fsPolicies.ntfsAclActive')
                        : t('fsPolicies.ntfsAclEnable')}
                    </button>
                  )}
                  <select
                    aria-label={t('fsPolicies.changeTierLabel', { path: policy.rootPath })}
                    disabled={busy}
                    value={policy.tier}
                    onChange={(e) =>
                      void handleChangePolicyTier(policy, e.target.value as FsAccessTier)
                    }
                    className="rounded-md border border-zinc-300 bg-white px-2 py-1 text-[11px] text-zinc-800 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-200"
                  >
                    {ACCESS_TIERS.map((option) => (
                      <option key={option} value={option}>
                        {t(`fsPolicies.tiers.${option}`)}
                      </option>
                    ))}
                  </select>
                  <button
                    type="button"
                    disabled={busy || Boolean(aclStatuses[policy.id]?.denyDeleteActive)}
                    title={
                      aclStatuses[policy.id]?.denyDeleteActive
                        ? t('fsPolicies.ntfsAclDisableBeforeDelete')
                        : undefined
                    }
                    aria-label={t('fsPolicies.deletePolicyLabel', { path: policy.rootPath })}
                    onClick={() => void handleDeletePolicy(policy.id)}
                    className="rounded-md border border-red-300/60 bg-white p-1 text-red-600 hover:bg-red-50 disabled:opacity-50 dark:border-red-900/60 dark:bg-zinc-950 dark:text-red-400 dark:hover:bg-red-950/40"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Shadow Backups (.myagent/trash-history/) with One-Click Restore */}
      <div className="space-y-2 border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <h3 className="flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
          <History className="h-3.5 w-3.5" />
          {t('fsPolicies.backupsTitle')}
        </h3>
        {backups.length === 0 ? (
          <p className="text-xs text-zinc-500 dark:text-zinc-400">{t('fsPolicies.emptyBackups')}</p>
        ) : (
          <div className="max-h-56 space-y-2 overflow-y-auto pr-1">
            {backups.map((backup) => (
              <div
                key={backup.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-zinc-200 bg-zinc-50/80 px-3 py-2 text-xs dark:border-zinc-800 dark:bg-zinc-900/50"
              >
                <div className="min-w-0">
                  <div className="break-all font-mono text-[11px] font-medium text-zinc-800 dark:text-zinc-200">
                    {backup.originalPath}
                  </div>
                  <div className="mt-0.5 flex flex-wrap items-center gap-2 text-[10px] text-zinc-500 dark:text-zinc-400">
                    <span>{t(`fsPolicies.backupReasons.${backup.reason}`)}</span>
                    <span>{t('fsPolicies.bytesLabel', { bytes: backup.sizeBytes })}</span>
                    <span>{backup.createdAt}</span>
                    {(backup.restoredAt || restoredNoticeId === backup.id) && (
                      <span className="font-medium text-emerald-600 dark:text-emerald-400">
                        {t('fsPolicies.restoredBadge')}
                      </span>
                    )}
                  </div>
                </div>

                <button
                  type="button"
                  disabled={busy}
                  aria-label={t('fsPolicies.restoreBackupLabel', { path: backup.originalPath })}
                  onClick={() => void handleRestoreBackup(backup.id)}
                  className="inline-flex items-center gap-1 rounded-md border border-indigo-400/50 bg-indigo-50 px-2.5 py-1 text-[11px] font-medium text-indigo-700 hover:bg-indigo-100 disabled:opacity-50 dark:bg-indigo-950/50 dark:text-indigo-300 dark:hover:bg-indigo-900/50"
                >
                  <RotateCcw className="h-3 w-3" />
                  {t('fsPolicies.restoreButton')}
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}

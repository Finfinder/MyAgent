import { invoke } from '@tauri-apps/api/core';
import {
  Check,
  Copy,
  Fingerprint,
  KeyRound,
  Lock,
  Plus,
  ShieldCheck,
  Trash2,
  Unlock,
} from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  VaultEntrySummarySchema,
  VaultStatusSchema,
  type VaultEntrySummary,
  type VaultEntryType,
  type VaultStatus,
} from '@myagent/shared';

interface SecretFieldSpec {
  key:
    | 'apiKey'
    | 'accessToken'
    | 'refreshToken'
    | 'username'
    | 'password'
    | 'clientSecret'
    | 'totpSeed';
  sensitive: boolean;
}

const FIELDS_BY_TYPE: Record<VaultEntryType, readonly SecretFieldSpec[]> = {
  api_key: [{ key: 'apiKey', sensitive: true }],
  oauth_token: [
    { key: 'accessToken', sensitive: true },
    { key: 'refreshToken', sensitive: true },
  ],
  smtp_imap: [
    { key: 'username', sensitive: false },
    { key: 'password', sensitive: true },
  ],
  cloud_storage: [
    { key: 'accessToken', sensitive: true },
    { key: 'clientSecret', sensitive: true },
  ],
  website_login: [
    { key: 'username', sensitive: false },
    { key: 'password', sensitive: true },
    { key: 'totpSeed', sensitive: true },
  ],
};

const ENTRY_TYPES: readonly VaultEntryType[] = [
  'api_key',
  'oauth_token',
  'smtp_imap',
  'cloud_storage',
  'website_login',
];

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function buildSubmittedSecrets(
  entryType: VaultEntryType,
  secretValues: Record<string, string>,
): Record<string, string> {
  const fields = FIELDS_BY_TYPE[entryType];
  const secrets: Record<string, string> = {};
  for (const field of fields) {
    const raw = secretValues[field.key] ?? '';
    // Validate non-blank input without trimming the secret itself, preserving whitespace-sensitive credentials.
    if (raw.trim().length > 0) {
      secrets[field.key] = raw;
    }
  }
  return secrets;
}

interface CredentialVaultCardProps {
  onVaultMutated?: () => void;
}

export function CredentialVaultCard({ onVaultMutated }: CredentialVaultCardProps = {}) {
  const { t } = useTranslation('settings');
  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [entries, setEntries] = useState<VaultEntrySummary[]>([]);
  const [busy, setBusy] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const copyTimerRef = useRef<number | null>(null);

  // Unlock / Master password controls
  const [unlockPassword, setUnlockPassword] = useState('');
  const [newMasterPassword, setNewMasterPassword] = useState('');
  const [currentMasterPassword, setCurrentMasterPassword] = useState('');

  // New entry form
  const [entryType, setEntryType] = useState<VaultEntryType>('api_key');
  const [name, setName] = useState('');
  const [serviceUrl, setServiceUrl] = useState('');
  const [secretValues, setSecretValues] = useState<Record<string, string>>({});

  const clearSensitiveFormState = useCallback(() => {
    setUnlockPassword('');
    setNewMasterPassword('');
    setCurrentMasterPassword('');
    setSecretValues({});
  }, []);

  const refreshVault = useCallback(async () => {
    if (!isTauriRuntime()) {
      return;
    }
    try {
      const [rawStatus, rawEntries] = await Promise.all([
        invoke<VaultStatus>('get_vault_status'),
        invoke<VaultEntrySummary[]>('list_vault_entries'),
      ]);
      const parsedStatus = VaultStatusSchema.parse(rawStatus);
      setStatus(parsedStatus);
      if (parsedStatus.locked) {
        clearSensitiveFormState();
      }
      setEntries(rawEntries.map((item) => VaultEntrySummarySchema.parse(item)));
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    }
  }, [clearSensitiveFormState]);

  useEffect(() => {
    void refreshVault();
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, [refreshVault]);

  const handleLock = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      const next = await invoke<VaultStatus>('lock_vault');
      const parsed = VaultStatusSchema.parse(next);
      setStatus(parsed);
      if (parsed.locked) {
        clearSensitiveFormState();
      }
      onVaultMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleUnlock = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      const next = await invoke<VaultStatus>('unlock_vault', {
        masterPassword: status?.protectionMode === 'master_password' ? unlockPassword : null,
      });
      setStatus(VaultStatusSchema.parse(next));
      setUnlockPassword('');
      await refreshVault();
      onVaultMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSetMasterPassword = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      const next = await invoke<VaultStatus>('set_vault_master_password', {
        newPassword: newMasterPassword,
        currentPassword:
          status?.protectionMode === 'master_password' ? currentMasterPassword : null,
      });
      setStatus(VaultStatusSchema.parse(next));
      setNewMasterPassword('');
      setCurrentMasterPassword('');
      onVaultMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDisableMasterPassword = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      const next = await invoke<VaultStatus>('disable_vault_master_password', {
        currentPassword: currentMasterPassword,
      });
      setStatus(VaultStatusSchema.parse(next));
      setCurrentMasterPassword('');
      onVaultMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleToggleWindowsHello = async (enabled: boolean) => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      const next = await invoke<VaultStatus>('set_vault_windows_hello', { enabled });
      setStatus(VaultStatusSchema.parse(next));
      onVaultMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCreateEntry = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      const secrets = buildSubmittedSecrets(entryType, secretValues);

      await invoke<VaultEntrySummary>('create_vault_entry', {
        input: {
          entryType,
          name,
          serviceUrl: serviceUrl.trim() || null,
          secrets,
        },
      });
      setName('');
      setServiceUrl('');
      setSecretValues({});
      await refreshVault();
      onVaultMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteEntry = async (id: string) => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke('delete_vault_entry', { id });
      await refreshVault();
      onVaultMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCopyHandle = async (entry: VaultEntrySummary) => {
    try {
      await navigator.clipboard.writeText(entry.handle);
      setCopiedId(entry.id);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedId((prev) => (prev === entry.id ? null : prev));
        copyTimerRef.current = null;
      }, 1500);
    } catch {
      // Clipboard may be unavailable in restricted contexts.
    }
  };

  const activeFields = FIELDS_BY_TYPE[entryType];
  const hasSecretValue = activeFields.some((f) => (secretValues[f.key] ?? '').trim().length > 0);
  const isLocked = status?.locked ?? false;

  return (
    <section className="space-y-5 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
      {/* Header & Lock status */}
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="flex items-center gap-2 text-base font-medium text-zinc-900 dark:text-white">
            <ShieldCheck className="h-4 w-4 text-emerald-500" />
            {t('vault.sectionTitle')}
          </h2>
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
            {t('vault.sectionDescription')}
          </p>
        </div>
        {status && (
          <div className="flex items-center gap-2">
            <span
              className={`inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-xs font-medium ${
                isLocked
                  ? 'border-amber-400/50 bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300'
                  : 'border-emerald-400/50 bg-emerald-50 text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300'
              }`}
            >
              {isLocked ? <Lock className="h-3 w-3" /> : <Unlock className="h-3 w-3" />}
              {isLocked ? t('vault.statusLocked') : t('vault.statusUnlocked')}
            </span>
            <span className="rounded-full border border-zinc-200 bg-zinc-100 px-2.5 py-0.5 text-xs text-zinc-600 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300">
              {t('vault.entriesCount', { count: status.entryCount })}
            </span>
          </div>
        )}
      </div>

      {errorMessage && (
        <div className="rounded-lg border border-red-300 bg-red-50 p-2.5 text-xs text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300">
          {errorMessage}
        </div>
      )}

      {/* Lock / Unlock bar */}
      {status && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-900/60">
          <div className="text-xs">
            <div className="uppercase tracking-wider text-zinc-500">
              {t('vault.protectionModeLabel')}
            </div>
            <div className="mt-0.5 font-medium text-zinc-800 dark:text-zinc-200">
              {t(`vault.modes.${status.protectionMode}`)}
            </div>
          </div>

          {isLocked ? (
            <form
              onSubmit={(e) => void handleUnlock(e)}
              className="flex flex-wrap items-center gap-2"
            >
              {status.protectionMode === 'master_password' && (
                <input
                  type="password"
                  required
                  disabled={busy}
                  value={unlockPassword}
                  onChange={(e) => setUnlockPassword(e.target.value)}
                  placeholder={t('vault.masterPasswordPlaceholder')}
                  className="rounded-lg border border-zinc-300 bg-white px-3 py-1.5 text-xs text-zinc-900 focus:border-indigo-500 focus:outline-none dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
                />
              )}
              <button
                type="submit"
                disabled={busy}
                className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
              >
                <Unlock className="h-3.5 w-3.5" />
                {t('vault.unlockButton')}
              </button>
            </form>
          ) : (
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleLock()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-3 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-200 dark:hover:bg-zinc-800"
            >
              <Lock className="h-3.5 w-3.5" />
              {t('vault.lockButton')}
            </button>
          )}
        </div>
      )}

      {/* Optional Master Password & Windows Hello configuration */}
      {status && !isLocked && (
        <div className="grid gap-3 border-t border-zinc-200 pt-4 sm:grid-cols-2 dark:border-zinc-800">
          <form
            onSubmit={(e) => void handleSetMasterPassword(e)}
            className="space-y-2 rounded-lg border border-zinc-200 bg-zinc-50/70 p-3 dark:border-zinc-800 dark:bg-zinc-900/40"
          >
            <div className="flex items-center gap-1.5 text-xs font-medium text-zinc-800 dark:text-zinc-200">
              <KeyRound className="h-3.5 w-3.5 text-indigo-500" />
              {t('vault.protectionTitle')}
            </div>
            {status.protectionMode === 'master_password' && (
              <input
                type="password"
                required
                disabled={busy}
                value={currentMasterPassword}
                onChange={(e) => setCurrentMasterPassword(e.target.value)}
                placeholder={t('vault.currentMasterPasswordPlaceholder')}
                className="w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
              />
            )}
            <input
              type="password"
              minLength={8}
              disabled={busy}
              value={newMasterPassword}
              onChange={(e) => setNewMasterPassword(e.target.value)}
              placeholder={t('vault.newMasterPasswordPlaceholder')}
              className="w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
            <div className="flex flex-wrap gap-2">
              <button
                type="submit"
                disabled={busy || newMasterPassword.length < 8}
                className="rounded-lg bg-indigo-600 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
              >
                {t('vault.enableMasterPassword')}
              </button>
              {status.protectionMode === 'master_password' && (
                <button
                  type="button"
                  disabled={busy || !currentMasterPassword}
                  onClick={() => void handleDisableMasterPassword()}
                  className="rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-300"
                >
                  {t('vault.disableMasterPassword')}
                </button>
              )}
            </div>
          </form>

          <div className="flex flex-col justify-between space-y-2 rounded-lg border border-zinc-200 bg-zinc-50/70 p-3 dark:border-zinc-800 dark:bg-zinc-900/40">
            <div>
              <div className="flex items-center gap-1.5 text-xs font-medium text-zinc-800 dark:text-zinc-200">
                <Fingerprint className="h-3.5 w-3.5 text-violet-500" />
                {t('vault.windowsHelloLabel')}
              </div>
              <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
                {status.windowsHelloAvailable
                  ? t('vault.windowsHelloAvailable')
                  : t('vault.windowsHelloUnavailable')}
              </p>
            </div>
            <div>
              {status.protectionMode === 'windows_hello' ? (
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleToggleWindowsHello(false)}
                  className="rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-300"
                >
                  {t('vault.disableWindowsHello')}
                </button>
              ) : (
                <button
                  type="button"
                  disabled={
                    busy ||
                    !status.windowsHelloAvailable ||
                    status.protectionMode === 'master_password'
                  }
                  onClick={() => void handleToggleWindowsHello(true)}
                  className="rounded-lg bg-violet-600 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-violet-500 disabled:opacity-50"
                >
                  {t('vault.enableWindowsHello')}
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      {/* Add Entry Form */}
      {!isLocked && (
        <form
          onSubmit={(e) => void handleCreateEntry(e)}
          className="space-y-3 border-t border-zinc-200 pt-4 dark:border-zinc-800"
        >
          <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
            {t('vault.addEntryTitle')}
          </h3>

          <div className="grid gap-3 sm:grid-cols-3">
            <div>
              <label
                htmlFor="vault-entry-type"
                className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
              >
                {t('vault.entryTypeLabel')}
              </label>
              <select
                id="vault-entry-type"
                disabled={busy}
                value={entryType}
                onChange={(e) => {
                  setEntryType(e.target.value as VaultEntryType);
                  setSecretValues({});
                }}
                className="mt-1 w-full rounded-lg border border-zinc-300 bg-zinc-50 px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
              >
                {ENTRY_TYPES.map((type) => (
                  <option key={type} value={type}>
                    {t(`vault.types.${type}`)}
                  </option>
                ))}
              </select>
            </div>

            <div>
              <label
                htmlFor="vault-entry-name"
                className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
              >
                {t('vault.nameLabel')}
              </label>
              <input
                id="vault-entry-name"
                type="text"
                required
                disabled={busy}
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder={t('vault.namePlaceholder')}
                className="mt-1 w-full rounded-lg border border-zinc-300 bg-zinc-50 px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
              />
            </div>

            <div>
              <label
                htmlFor="vault-entry-url"
                className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
              >
                {t('vault.serviceUrlLabel')}
              </label>
              <input
                id="vault-entry-url"
                type="text"
                disabled={busy}
                value={serviceUrl}
                onChange={(e) => setServiceUrl(e.target.value)}
                placeholder={t('vault.serviceUrlPlaceholder')}
                className="mt-1 w-full rounded-lg border border-zinc-300 bg-zinc-50 px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
              />
            </div>
          </div>

          <div className="grid gap-3 sm:grid-cols-2">
            {activeFields.map((field) => (
              <div key={field.key}>
                <label
                  htmlFor={`vault-field-${field.key}`}
                  className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
                >
                  {t(`vault.fields.${field.key}`)}
                </label>
                <input
                  id={`vault-field-${field.key}`}
                  type={field.sensitive ? 'password' : 'text'}
                  autoComplete="off"
                  disabled={busy}
                  value={secretValues[field.key] ?? ''}
                  onChange={(e) =>
                    setSecretValues((prev) => ({ ...prev, [field.key]: e.target.value }))
                  }
                  className="mt-1 w-full rounded-lg border border-zinc-300 bg-zinc-50 px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                />
              </div>
            ))}
          </div>

          <button
            type="submit"
            disabled={busy || !name.trim() || !hasSecretValue}
            className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
          >
            <Plus className="h-3.5 w-3.5" />
            {t('vault.addButton')}
          </button>
        </form>
      )}

      {/* Stored entries list (metadata only) */}
      <div className="space-y-2 border-t border-zinc-200 pt-4 dark:border-zinc-800">
        <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
          {t('vault.savedEntriesTitle')}
        </h3>
        {entries.length === 0 ? (
          <p className="text-xs text-zinc-500 dark:text-zinc-400">{t('vault.emptyEntries')}</p>
        ) : (
          <div className="space-y-2">
            {entries.map((entry) => (
              <div
                key={entry.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-zinc-200 bg-zinc-50/80 px-3 py-2 text-xs dark:border-zinc-800 dark:bg-zinc-900/50"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="font-medium text-zinc-900 dark:text-zinc-100">
                      {entry.name}
                    </span>
                    <span className="rounded bg-zinc-200 px-1.5 py-0.5 text-[10px] text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300">
                      {t(`vault.types.${entry.entryType}`)}
                    </span>
                  </div>
                  <div className="mt-0.5 font-mono text-[11px] text-zinc-500 dark:text-zinc-400">
                    {entry.handle}
                    {entry.serviceUrl ? ` · ${entry.serviceUrl}` : ''}
                  </div>
                </div>

                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    aria-label={t('vault.copyHandleLabel', { name: entry.name })}
                    onClick={() => void handleCopyHandle(entry)}
                    className="inline-flex items-center gap-1 rounded-md border border-zinc-300 bg-white px-2 py-1 text-[11px] text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-300 dark:hover:bg-zinc-800"
                  >
                    {copiedId === entry.id ? (
                      <>
                        <Check className="h-3 w-3 text-emerald-500" />
                        {t('vault.copiedHandle')}
                      </>
                    ) : (
                      <Copy className="h-3 w-3" />
                    )}
                  </button>
                  <button
                    type="button"
                    disabled={busy || isLocked}
                    aria-label={t('vault.deleteEntryLabel', { name: entry.name })}
                    onClick={() => void handleDeleteEntry(entry.id)}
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
    </section>
  );
}

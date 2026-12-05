import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  CheckCircle2,
  FolderCog,
  FolderOpen,
  KeyRound,
  Lock,
  ShieldCheck,
  Trash2,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  HfDownloadSettingsSchema,
  HfTokenStatusSchema,
  type HfDownloadSettings,
  type HfTokenStatus,
} from '@myagent/shared';

interface HuggingFaceSettingsCardProps {
  onTokenMutated?: () => void;
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function HuggingFaceSettingsCard({ onTokenMutated }: HuggingFaceSettingsCardProps) {
  const { t } = useTranslation('settings');
  const [status, setStatus] = useState<HfTokenStatus | null>(null);
  const [downloadSettings, setDownloadSettings] = useState<HfDownloadSettings | null>(null);
  const [tokenInput, setTokenInput] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadState = useCallback(async () => {
    if (!isTauriRuntime()) {
      return;
    }
    try {
      const [rawStatus, rawSettings] = await Promise.all([
        invoke<HfTokenStatus>('get_hf_token_status'),
        invoke<HfDownloadSettings>('get_hf_download_settings'),
      ]);
      setStatus(HfTokenStatusSchema.parse(rawStatus));
      setDownloadSettings(HfDownloadSettingsSchema.parse(rawSettings));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    void loadState();
  }, [loadState]);

  const handleSaveToken = async () => {
    const trimmed = tokenInput.trim();
    if (!trimmed || !isTauriRuntime()) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const updated = HfTokenStatusSchema.parse(
        await invoke<HfTokenStatus>('save_hf_token', { token: trimmed }),
      );
      setStatus(updated);
      setTokenInput('');
      setNotice(t('huggingface.savedNotice'));
      onTokenMutated?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleVerifyToken = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const updated = HfTokenStatusSchema.parse(await invoke<HfTokenStatus>('verify_hf_token'));
      setStatus(updated);
      setNotice(
        t('huggingface.verifiedNotice', {
          username: updated.username ?? 'hf-user',
        }),
      );
      onTokenMutated?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteToken = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const updated = HfTokenStatusSchema.parse(await invoke<HfTokenStatus>('delete_hf_token'));
      setStatus(updated);
      setNotice(t('huggingface.deletedNotice'));
      onTokenMutated?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleOpenModelsDir = async () => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      await invoke<string>('open_models_directory');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleChangeModelsDir = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const raw = await invoke<HfDownloadSettings | null>('pick_models_directory');
      if (raw) {
        const updated = HfDownloadSettingsSchema.parse(raw);
        setDownloadSettings(updated);
        setNotice(t('huggingface.dirUpdatedNotice', { dir: updated.modelsDir }));
        onTokenMutated?.();
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const vaultLocked = status?.vaultLocked ?? false;

  return (
    <section
      data-testid="hf-settings-card"
      className="space-y-4 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70"
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="flex items-center gap-2 text-base font-medium text-zinc-900 dark:text-white">
            <KeyRound className="h-4 w-4 text-indigo-500" />
            {t('huggingface.sectionTitle')}
          </h2>
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
            {t('huggingface.sectionDescription')}
          </p>
        </div>

        <div className="flex items-center gap-2">
          {vaultLocked ? (
            <span className="inline-flex items-center gap-1.5 rounded-full border border-amber-500/40 bg-amber-500/10 px-2.5 py-0.5 text-xs font-medium text-amber-600 dark:text-amber-300">
              <Lock className="h-3.5 w-3.5" />
              {t('huggingface.statusVaultLocked')}
            </span>
          ) : status?.configured ? (
            <span className="inline-flex items-center gap-1.5 rounded-full border border-emerald-500/40 bg-emerald-500/10 px-2.5 py-0.5 text-xs font-medium text-emerald-700 dark:text-emerald-300">
              <CheckCircle2 className="h-3.5 w-3.5" />
              {status.username
                ? t('huggingface.statusVerified', { username: status.username })
                : t('huggingface.statusConfigured', {
                    preview: status.tokenPreview ?? 'hf_••••••••',
                  })}
            </span>
          ) : (
            <span className="inline-flex items-center rounded-full border border-zinc-300 bg-zinc-100 px-2.5 py-0.5 text-xs text-zinc-600 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-400">
              {t('huggingface.statusNotConfigured')}
            </span>
          )}
        </div>
      </div>

      {error && (
        <div
          role="alert"
          className="rounded-lg border border-red-300 bg-red-50 px-3 py-2 text-xs text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300"
        >
          {error}
        </div>
      )}

      {notice && (
        <div className="rounded-lg border border-emerald-300 bg-emerald-50 px-3 py-2 text-xs text-emerald-700 dark:border-emerald-900/60 dark:bg-emerald-950/40 dark:text-emerald-300">
          {notice}
        </div>
      )}

      <div className="space-y-2 rounded-lg border border-zinc-200 bg-zinc-50 p-3 dark:border-zinc-800 dark:bg-zinc-900/40">
        <label className="block text-xs font-medium text-zinc-700 dark:text-zinc-300">
          {t('huggingface.tokenLabel')}
        </label>
        <div className="flex flex-wrap items-center gap-2">
          <input
            type="password"
            value={tokenInput}
            onChange={(e) => setTokenInput(e.target.value)}
            placeholder={t('huggingface.tokenPlaceholder')}
            autoComplete="off"
            disabled={busy || vaultLocked}
            data-testid="hf-token-input"
            className="min-w-56 flex-1 rounded-lg border border-zinc-300 bg-white px-3 py-1.5 font-mono text-sm text-zinc-900 placeholder:text-zinc-400 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
          />
          <button
            type="button"
            onClick={() => void handleSaveToken()}
            disabled={busy || vaultLocked || tokenInput.trim().length < 8}
            data-testid="hf-token-save-btn"
            className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-sm font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
          >
            <ShieldCheck className="h-4 w-4" />
            {t('huggingface.saveButton')}
          </button>
          {status?.configured && (
            <>
              <button
                type="button"
                onClick={() => void handleVerifyToken()}
                disabled={busy || vaultLocked}
                data-testid="hf-token-verify-btn"
                className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-3 py-1.5 text-sm font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
              >
                <CheckCircle2 className="h-4 w-4" />
                {t('huggingface.verifyButton')}
              </button>
              <button
                type="button"
                onClick={() => void handleDeleteToken()}
                disabled={busy || vaultLocked}
                data-testid="hf-token-delete-btn"
                className="inline-flex items-center gap-1.5 rounded-lg border border-red-300 bg-red-50 px-2.5 py-1.5 text-sm font-medium text-red-700 hover:bg-red-100 disabled:opacity-50 dark:border-red-900/60 dark:bg-red-950/30 dark:text-red-300 dark:hover:bg-red-950/50"
              >
                <Trash2 className="h-4 w-4" />
                {t('huggingface.deleteButton')}
              </button>
            </>
          )}
        </div>
        <p className="text-[11px] text-zinc-500 dark:text-zinc-400">{t('huggingface.tokenHint')}</p>
      </div>

      {downloadSettings && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs dark:border-zinc-800 dark:bg-zinc-900/40">
          <div className="min-w-0 flex-1">
            <span className="text-zinc-500 dark:text-zinc-400">
              {t('huggingface.modelsDirLabel')}:{' '}
            </span>
            <span
              data-testid="hf-models-dir-path"
              className="break-all font-mono text-zinc-800 dark:text-zinc-200"
            >
              {downloadSettings.modelsDir}
            </span>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleChangeModelsDir()}
              data-testid="hf-change-models-dir-btn"
              className="inline-flex items-center gap-1.5 rounded-lg border border-indigo-500/40 bg-indigo-500/10 px-2.5 py-1 text-xs font-medium text-indigo-700 hover:bg-indigo-500/20 disabled:opacity-50 dark:text-indigo-300"
            >
              <FolderCog className="h-3.5 w-3.5" />
              {t('huggingface.changeDirButton')}
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleOpenModelsDir()}
              data-testid="hf-open-models-dir-btn"
              className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
            >
              <FolderOpen className="h-3.5 w-3.5" />
              {t('huggingface.openDirButton')}
            </button>
          </div>
        </div>
      )}
    </section>
  );
}

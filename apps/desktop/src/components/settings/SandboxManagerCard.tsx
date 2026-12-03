import { invoke } from '@tauri-apps/api/core';
import { Box, CheckCircle2, Play, RefreshCw, Save, XCircle } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  SandboxConfigSchema,
  SandboxEnvironmentStatusSchema,
  SandboxExecutionResultSchema,
  type SandboxBackendKind,
  type SandboxConfig,
  type SandboxEnvironmentStatus,
  type SandboxExecutionResult,
  type SandboxMountMode,
} from '@myagent/shared';

interface SandboxManagerCardProps {
  onSandboxMutated?: () => void;
}

const BACKEND_OPTIONS: readonly SandboxBackendKind[] = [
  'auto',
  'docker',
  'podman',
  'wsl2',
  'windows_native',
];

const DEFAULT_CONFIG: SandboxConfig = {
  preferredBackend: 'auto',
  memoryLimitMb: 512,
  cpuLimitPercent: 50,
  maxProcesses: 32,
  timeoutSeconds: 30,
  networkEnabled: false,
  containerImage: 'alpine:3.20',
};

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function SandboxManagerCard({ onSandboxMutated }: SandboxManagerCardProps = {}) {
  const { t } = useTranslation('settings');
  const [envStatus, setEnvStatus] = useState<SandboxEnvironmentStatus | null>(null);
  const [config, setConfig] = useState<SandboxConfig>(DEFAULT_CONFIG);
  const [savedNotice, setSavedNotice] = useState(false);

  const [testCommand, setTestCommand] = useState('echo sandbox_ready');
  const [mountHostPath, setMountHostPath] = useState('');
  const [mountContainerPath, setMountContainerPath] = useState('/mnt/data');
  const [mountMode, setMountMode] = useState<SandboxMountMode>('ro');
  const [execResult, setExecResult] = useState<SandboxExecutionResult | null>(null);

  const [busy, setBusy] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const refreshSandbox = useCallback(async () => {
    if (!isTauriRuntime()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    try {
      const [rawEnv, rawCfg] = await Promise.all([
        invoke<SandboxEnvironmentStatus>('get_sandbox_environment'),
        invoke<SandboxConfig>('get_sandbox_config'),
      ]);
      setEnvStatus(SandboxEnvironmentStatusSchema.parse(rawEnv));
      setConfig(SandboxConfigSchema.parse(rawCfg));
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void refreshSandbox();
  }, [refreshSandbox]);

  const handleSaveConfig = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!isTauriRuntime()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    setSavedNotice(false);
    try {
      const validated = SandboxConfigSchema.parse(config);
      const saved = await invoke<SandboxConfig>('set_sandbox_config', { config: validated });
      setConfig(SandboxConfigSchema.parse(saved));
      setSavedNotice(true);
      onSandboxMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRunTest = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!isTauriRuntime() || !testCommand.trim()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    try {
      const mounts = mountHostPath.trim()
        ? [
            {
              hostPath: mountHostPath.trim(),
              containerPath: mountContainerPath.trim() || '/mnt/data',
              mode: mountMode,
            },
          ]
        : [];
      const raw = await invoke<SandboxExecutionResult>('run_sandbox_command', {
        command: testCommand.trim(),
        mounts,
        backendOverride: null,
        configOverride: SandboxConfigSchema.parse(config),
      });
      setExecResult(SandboxExecutionResultSchema.parse(raw));
      onSandboxMutated?.();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="space-y-5 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 className="flex items-center gap-2 text-base font-medium text-zinc-900 dark:text-white">
            <Box className="h-4 w-4 text-emerald-500" />
            {t('sandbox.sectionTitle')}
          </h2>
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
            {t('sandbox.sectionDescription')}
          </p>
        </div>
        <button
          type="button"
          disabled={busy}
          onClick={() => void refreshSandbox()}
          className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
        >
          <RefreshCw className="h-3.5 w-3.5" />
          {t('sandbox.refreshButton')}
        </button>
      </div>

      {errorMessage && (
        <div className="rounded-lg border border-red-300 bg-red-50 p-2.5 text-xs text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300">
          {errorMessage}
        </div>
      )}

      {/* Detected Sandbox Runtimes */}
      <div className="space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
            {t('sandbox.detectedRuntimesTitle')}
          </h3>
          {envStatus?.recommendedBackend && (
            <span className="rounded-full border border-emerald-400/50 bg-emerald-50 px-2.5 py-0.5 text-[11px] font-medium text-emerald-700 dark:bg-emerald-950/40 dark:text-emerald-300">
              {t('sandbox.recommendedBadge', {
                backend: t(`sandbox.backends.${envStatus.recommendedBackend}`),
              })}
            </span>
          )}
        </div>
        <div className="grid gap-2 sm:grid-cols-2">
          {(envStatus?.backends ?? []).map((probe) => (
            <div
              key={probe.backend}
              data-testid={`sandbox-probe-${probe.backend}`}
              className="flex items-start justify-between gap-2 rounded-lg border border-zinc-200 bg-zinc-50/70 px-3 py-2 text-xs dark:border-zinc-800 dark:bg-zinc-900/50"
            >
              <div className="min-w-0">
                <div className="font-medium text-zinc-900 dark:text-zinc-100">
                  {t(`sandbox.backends.${probe.backend}`)}
                </div>
                <div className="mt-0.5 truncate text-[11px] text-zinc-500 dark:text-zinc-400">
                  {probe.version ?? probe.details}
                </div>
              </div>
              <span
                className={`inline-flex shrink-0 items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${
                  probe.available
                    ? 'border-emerald-400/50 bg-emerald-50 text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300'
                    : 'border-zinc-300 bg-zinc-100 text-zinc-500 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-400'
                }`}
              >
                {probe.available ? (
                  <CheckCircle2 className="h-3 w-3" />
                ) : (
                  <XCircle className="h-3 w-3" />
                )}
                {probe.available ? t('sandbox.availableLabel') : t('sandbox.unavailableLabel')}
              </span>
            </div>
          ))}
        </div>
      </div>

      {/* Sandbox Resource & Isolation Defaults */}
      <form
        onSubmit={(e) => void handleSaveConfig(e)}
        className="space-y-3 rounded-lg border border-zinc-200 bg-zinc-50/70 p-3 dark:border-zinc-800 dark:bg-zinc-900/40"
      >
        <div className="grid gap-3 sm:grid-cols-3">
          <div>
            <label
              htmlFor="sandbox-backend"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('sandbox.backendLabel')}
            </label>
            <select
              id="sandbox-backend"
              disabled={busy}
              value={config.preferredBackend}
              onChange={(e) => {
                setSavedNotice(false);
                setConfig((prev) => ({
                  ...prev,
                  preferredBackend: e.target.value as SandboxBackendKind,
                }));
              }}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {BACKEND_OPTIONS.map((opt) => (
                <option key={opt} value={opt}>
                  {t(`sandbox.backends.${opt}`)}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label
              htmlFor="sandbox-memory"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('sandbox.memoryLimitLabel')}
            </label>
            <input
              id="sandbox-memory"
              type="number"
              min={64}
              max={32768}
              disabled={busy}
              value={config.memoryLimitMb}
              onChange={(e) => {
                setSavedNotice(false);
                setConfig((prev) => ({
                  ...prev,
                  memoryLimitMb: Number(e.target.value) || 64,
                }));
              }}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          <div>
            <label
              htmlFor="sandbox-cpu"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('sandbox.cpuLimitLabel')}
            </label>
            <input
              id="sandbox-cpu"
              type="number"
              min={10}
              max={100}
              disabled={busy}
              value={config.cpuLimitPercent}
              onChange={(e) => {
                setSavedNotice(false);
                setConfig((prev) => ({
                  ...prev,
                  cpuLimitPercent: Number(e.target.value) || 10,
                }));
              }}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>
        </div>

        <div className="grid gap-3 sm:grid-cols-3">
          <div>
            <label
              htmlFor="sandbox-timeout"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('sandbox.timeoutLabel')}
            </label>
            <input
              id="sandbox-timeout"
              type="number"
              min={1}
              max={600}
              disabled={busy}
              value={config.timeoutSeconds}
              onChange={(e) => {
                setSavedNotice(false);
                setConfig((prev) => ({
                  ...prev,
                  timeoutSeconds: Number(e.target.value) || 1,
                }));
              }}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          <div className="sm:col-span-2">
            <label
              htmlFor="sandbox-image"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('sandbox.containerImageLabel')}
            </label>
            <input
              id="sandbox-image"
              type="text"
              disabled={busy}
              value={config.containerImage}
              onChange={(e) => {
                setSavedNotice(false);
                setConfig((prev) => ({ ...prev, containerImage: e.target.value }));
              }}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <label className="inline-flex items-center gap-2 text-xs text-zinc-700 dark:text-zinc-300">
            <input
              id="sandbox-network"
              type="checkbox"
              disabled={busy}
              checked={config.networkEnabled}
              onChange={(e) => {
                setSavedNotice(false);
                setConfig((prev) => ({ ...prev, networkEnabled: e.target.checked }));
              }}
              className="rounded border-zinc-300 dark:border-zinc-700"
            />
            {t('sandbox.networkToggleLabel')}
          </label>

          <div className="flex items-center gap-2">
            {savedNotice && (
              <span className="text-xs font-medium text-emerald-600 dark:text-emerald-400">
                {t('sandbox.savedNotice')}
              </span>
            )}
            <button
              type="submit"
              disabled={busy}
              className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
            >
              <Save className="h-3.5 w-3.5" />
              {t('sandbox.saveConfigButton')}
            </button>
          </div>
        </div>
      </form>

      {/* Interactive Sandbox Test Runner */}
      <form
        onSubmit={(e) => void handleRunTest(e)}
        className="space-y-3 border-t border-zinc-200 pt-4 dark:border-zinc-800"
      >
        <h3 className="text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
          {t('sandbox.testRunnerTitle')}
        </h3>

        <div className="grid gap-3 sm:grid-cols-4">
          <div className="sm:col-span-2">
            <label
              htmlFor="sandbox-mount-host"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('sandbox.mountHostLabel')}
            </label>
            <input
              id="sandbox-mount-host"
              type="text"
              disabled={busy}
              value={mountHostPath}
              onChange={(e) => setMountHostPath(e.target.value)}
              placeholder={t('sandbox.mountHostPlaceholder')}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>
          <div>
            <label
              htmlFor="sandbox-mount-target"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('sandbox.mountTargetLabel')}
            </label>
            <input
              id="sandbox-mount-target"
              type="text"
              disabled={busy}
              value={mountContainerPath}
              onChange={(e) => setMountContainerPath(e.target.value)}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>
          <div>
            <label
              htmlFor="sandbox-mount-mode"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('sandbox.mountModeLabel')}
            </label>
            <select
              id="sandbox-mount-mode"
              disabled={busy}
              value={mountMode}
              onChange={(e) => setMountMode(e.target.value as SandboxMountMode)}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              <option value="ro">{t('sandbox.mountModes.ro')}</option>
              <option value="rw">{t('sandbox.mountModes.rw')}</option>
            </select>
          </div>
        </div>

        <div>
          <label
            htmlFor="sandbox-test-command"
            className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
          >
            {t('sandbox.commandLabel')}
          </label>
          <div className="mt-1 flex flex-col gap-2 sm:flex-row">
            <input
              id="sandbox-test-command"
              type="text"
              autoComplete="off"
              disabled={busy}
              value={testCommand}
              onChange={(e) => setTestCommand(e.target.value)}
              placeholder={t('sandbox.commandPlaceholder')}
              className="flex-1 rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
            <button
              type="submit"
              disabled={busy || !testCommand.trim()}
              className="inline-flex items-center justify-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
            >
              <Play className="h-3.5 w-3.5" />
              {t('sandbox.runButton')}
            </button>
          </div>
        </div>

        {execResult && (
          <div
            data-testid="sandbox-exec-result"
            className="space-y-2 rounded-lg border border-zinc-200 bg-zinc-50 p-3 text-xs dark:border-zinc-800 dark:bg-zinc-900/60"
          >
            <div className="flex flex-wrap items-center gap-2">
              <span className="rounded bg-zinc-200 px-2 py-0.5 font-mono text-[10px] font-semibold text-zinc-800 dark:bg-zinc-800 dark:text-zinc-200">
                {t(`sandbox.backends.${execResult.backendUsed}`)}
              </span>
              <span className="font-mono text-[11px] text-zinc-600 dark:text-zinc-400">
                {execResult.timedOut
                  ? t('sandbox.timedOutLabel')
                  : t('sandbox.exitCodeLabel', { code: execResult.exitCode ?? -1 })}
              </span>
              <span className="font-mono text-[11px] text-zinc-500 dark:text-zinc-400">
                {t('sandbox.durationLabel', { ms: execResult.durationMs })}
              </span>
            </div>
            {execResult.stdout && (
              <pre className="max-h-36 overflow-auto rounded bg-white p-2 font-mono text-[11px] text-zinc-800 dark:bg-zinc-950 dark:text-zinc-200">
                {execResult.stdout}
              </pre>
            )}
            {execResult.stderr && (
              <pre className="max-h-28 overflow-auto rounded bg-red-50/70 p-2 font-mono text-[11px] text-red-700 dark:bg-red-950/40 dark:text-red-300">
                {execResult.stderr}
              </pre>
            )}
          </div>
        )}
      </form>
    </section>
  );
}

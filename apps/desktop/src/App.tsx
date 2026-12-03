import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { EngineHealth, SidecarStatus } from '@myagent/shared';

interface BootstrapInfo {
  dataDir: string;
  dbPath: string;
  sidecar: SidecarStatus;
}

export function App() {
  const [info, setInfo] = useState<BootstrapInfo | null>(null);
  const [health, setHealth] = useState<EngineHealth | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const load = async () => {
      try {
        const bootstrap = await invoke<BootstrapInfo>('get_bootstrap_info');
        if (!active) return;
        setInfo(bootstrap);
        const engineHealth = await invoke<EngineHealth>('ping_engine');
        if (!active) return;
        setHealth(engineHealth);
      } catch (err) {
        if (!active) return;
        setError(err instanceof Error ? err.message : String(err));
      }
    };
    void load();
    return () => {
      active = false;
    };
  }, []);

  return (
    <main className="flex min-h-screen flex-col items-center justify-center p-8">
      <div className="w-full max-w-2xl rounded-2xl border border-zinc-800 bg-zinc-900/70 p-6 shadow-xl">
        <h1 className="text-2xl font-semibold tracking-tight text-white">MyAgent — Phase 0 Core</h1>
        <p className="mt-1 text-sm text-zinc-400">
          Tauri 2 + Rust SQLite (WAL) + Authenticated TypeScript Orchestrator Sidecar
        </p>

        {error && (
          <div className="mt-4 rounded-lg border border-red-900/60 bg-red-950/40 p-3 text-sm text-red-300">
            {error}
          </div>
        )}

        <div className="mt-6 grid gap-3 text-sm">
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-3">
            <div className="text-xs uppercase tracking-wider text-zinc-500">Data Directory</div>
            <div className="mt-1 font-mono text-zinc-200">{info?.dataDir ?? 'Loading...'}</div>
          </div>
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-3">
            <div className="text-xs uppercase tracking-wider text-zinc-500">SQLite Database</div>
            <div className="mt-1 font-mono text-zinc-200">{info?.dbPath ?? 'Loading...'}</div>
          </div>
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-3">
            <div className="text-xs uppercase tracking-wider text-zinc-500">Sidecar Supervisor</div>
            <div className="mt-1 font-mono text-zinc-200">
              {info
                ? `running=${String(info.sidecar.running)} port=${info.sidecar.port} pid=${info.sidecar.pid ?? 'none'} restarts=${info.sidecar.restartCount}`
                : 'Loading...'}
            </div>
          </div>
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/60 p-3">
            <div className="text-xs uppercase tracking-wider text-zinc-500">Engine RPC Health</div>
            <div className="mt-1 font-mono text-emerald-400">
              {health
                ? `${health.status.toUpperCase()} (v${health.version}, pid=${health.pid})`
                : 'Checking...'}
            </div>
          </div>
        </div>
      </div>
    </main>
  );
}

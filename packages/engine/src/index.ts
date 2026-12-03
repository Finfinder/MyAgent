import os from 'node:os';
import path from 'node:path';
import { startEngineServer } from './server.js';

async function main(): Promise<void> {
  const port = Number(process.env.MYAGENT_RPC_PORT ?? '0');
  const token = process.env.MYAGENT_RPC_TOKEN;
  const dataDir = process.env.MYAGENT_DATA_DIR ?? path.join(os.homedir(), '.myagent');

  if (!token) {
    console.error('[engine] MYAGENT_RPC_TOKEN is required');
    process.exit(1);
  }

  const running = await startEngineServer({
    port: Number.isFinite(port) ? port : 0,
    token,
    dataDir,
  });

  // Machine-readable readiness line for the Rust Process Supervisor
  console.log(JSON.stringify({ event: 'ready', port: running.port, pid: process.pid }));

  const shutdown = async () => {
    await running.close();
    process.exit(0);
  };

  process.on('SIGINT', () => {
    void shutdown();
  });
  process.on('SIGTERM', () => {
    void shutdown();
  });
}

void main();

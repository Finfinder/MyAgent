import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { startEngineServer, type RunningEngineServer } from '../src/server.js';

describe('engine RPC server', () => {
  const token = 'test-secret-token-12345';
  let server: RunningEngineServer;

  beforeAll(async () => {
    server = await startEngineServer({
      port: 0,
      token,
      dataDir: 'C:\\temp\\.myagent-test',
    });
  });

  afterAll(async () => {
    await server.close();
  });

  it('rejects unauthenticated requests with 401', async () => {
    const res = await fetch(`http://127.0.0.1:${server.port}/health`);
    expect(res.status).toBe(401);
  });

  it('returns health status with valid bearer token', async () => {
    const res = await fetch(`http://127.0.0.1:${server.port}/health`, {
      headers: { Authorization: `Bearer ${token}` },
    });
    expect(res.status).toBe(200);
    const json = (await res.json()) as { status: string; dataDir: string };
    expect(json.status).toBe('ok');
    expect(json.dataDir).toBe('C:\\temp\\.myagent-test');
  });

  it('handles JSON-RPC system.ping', async () => {
    const res = await fetch(`http://127.0.0.1:${server.port}/rpc`, {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json',
      },
      body: JSON.stringify({
        jsonrpc: '2.0',
        id: 42,
        method: 'system.ping',
        params: { check: 'ok' },
      }),
    });
    expect(res.status).toBe(200);
    const json = (await res.json()) as {
      id: number;
      result: { pong: boolean; echo: { check: string } };
    };
    expect(json.id).toBe(42);
    expect(json.result.pong).toBe(true);
    expect(json.result.echo.check).toBe('ok');
  });
});

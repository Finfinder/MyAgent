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

  it('scrubs leaked secrets over JSON-RPC security.scrubOutput and security.validatePrompt', async () => {
    const scrubRes = await fetch(`http://127.0.0.1:${server.port}/rpc`, {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json',
      },
      body: JSON.stringify({
        jsonrpc: '2.0',
        id: 43,
        method: 'security.scrubOutput',
        params: {
          channel: 'http_response',
          text: 'Authorization: Bearer ghp_1234567890abcdefghij1234567890',
        },
      }),
    });
    expect(scrubRes.status).toBe(200);
    const scrubJson = (await scrubRes.json()) as {
      result: { scrubbedText: string; redactionCount: number };
    };
    expect(scrubJson.result.redactionCount).toBeGreaterThanOrEqual(1);
    expect(scrubJson.result.scrubbedText).not.toContain('ghp_1234567890');

    const promptRes = await fetch(`http://127.0.0.1:${server.port}/rpc`, {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json',
      },
      body: JSON.stringify({
        jsonrpc: '2.0',
        id: 44,
        method: 'security.validatePrompt',
        params: {
          prompt: 'Call API with vault://openai-1 and never sk-proj-1234567890ABCDEFGHIJKLMN',
        },
      }),
    });
    expect(promptRes.status).toBe(200);
    const promptJson = (await promptRes.json()) as {
      result: {
        safePrompt: string;
        hadLeaks: boolean;
        referencedHandles: Array<{ id: string }>;
      };
    };
    expect(promptJson.result.hadLeaks).toBe(true);
    expect(promptJson.result.safePrompt).toContain('vault://openai-1');
    expect(promptJson.result.safePrompt).not.toContain('sk-proj-1234567890');
    expect(promptJson.result.referencedHandles[0]?.id).toBe('openai-1');
  });
});

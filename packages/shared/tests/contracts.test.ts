import { describe, expect, it } from 'vitest';
import { EngineHealthSchema, RpcRequestSchema, SidecarStatusSchema } from '../src/contracts.js';

describe('shared contracts', () => {
  it('validates EngineHealth payload', () => {
    const parsed = EngineHealthSchema.parse({
      status: 'ok',
      version: '0.1.0',
      pid: 1234,
      uptimeSeconds: 12.5,
      dataDir: 'C:\\Users\\Test\\.myagent',
      timestamp: new Date().toISOString(),
    });
    expect(parsed.status).toBe('ok');
  });

  it('validates RpcRequest payload', () => {
    const parsed = RpcRequestSchema.parse({
      jsonrpc: '2.0',
      id: 1,
      method: 'system.ping',
      params: { hello: 'world' },
    });
    expect(parsed.method).toBe('system.ping');
  });

  it('rejects negative port in SidecarStatus', () => {
    const res = SidecarStatusSchema.safeParse({
      running: false,
      port: -1,
      pid: null,
      restartCount: 0,
      lastError: null,
    });
    expect(res.success).toBe(false);
  });
});

import crypto from 'node:crypto';
import http, { type IncomingMessage, type ServerResponse } from 'node:http';
import { WebSocketServer, type WebSocket } from 'ws';
import {
  EngineHealthSchema,
  RpcRequestSchema,
  ScrubChannelSchema,
  type RpcResponse,
} from '@myagent/shared';
import { enforceZeroSecretPrompt, scrubText } from './scrubber.js';

export interface EngineServerOptions {
  host?: string;
  port: number;
  token: string;
  dataDir: string;
  version?: string;
}

export interface RunningEngineServer {
  port: number;
  close: () => Promise<void>;
}

function timingSafeBearerMatch(authHeader: string | undefined, expectedToken: string): boolean {
  if (!authHeader || !authHeader.startsWith('Bearer ')) {
    return false;
  }
  const provided = authHeader.slice('Bearer '.length);
  const a = Buffer.from(provided, 'utf8');
  const b = Buffer.from(expectedToken, 'utf8');
  if (a.length !== b.length) {
    return false;
  }
  return crypto.timingSafeEqual(a, b);
}

function sendJson(res: ServerResponse, statusCode: number, payload: unknown): void {
  const body = JSON.stringify(payload);
  res.writeHead(statusCode, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
  });
  res.end(body);
}

async function readJsonBody(req: IncomingMessage): Promise<unknown> {
  const chunks: Buffer[] = [];
  for await (const chunk of req) {
    chunks.push(typeof chunk === 'string' ? Buffer.from(chunk) : chunk);
  }
  const raw = Buffer.concat(chunks).toString('utf8');
  if (!raw) {
    return {};
  }
  return JSON.parse(raw) as unknown;
}

/**
 * Starts the authenticated local HTTP + WebSocket RPC server for the MyAgent engine sidecar.
 */
export async function startEngineServer(
  options: EngineServerOptions,
): Promise<RunningEngineServer> {
  const host = options.host ?? '127.0.0.1';
  const version = options.version ?? '0.1.0';
  const startedAt = Date.now();

  const buildHealth = () =>
    EngineHealthSchema.parse({
      status: 'ok',
      version,
      pid: process.pid,
      uptimeSeconds: Math.round(((Date.now() - startedAt) / 1000) * 100) / 100,
      dataDir: options.dataDir,
      timestamp: new Date().toISOString(),
    });

  const handleRpcMethod = async (
    method: string,
    params: Record<string, unknown> | undefined,
    onShutdownRequested: () => void,
  ): Promise<unknown> => {
    switch (method) {
      case 'system.ping':
        return { pong: true, echo: params ?? null, timestamp: new Date().toISOString() };
      case 'system.health':
        return buildHealth();
      case 'system.shutdown':
        setImmediate(onShutdownRequested);
        return { shuttingDown: true };
      case 'security.scrubOutput': {
        const text = typeof params?.text === 'string' ? params.text : null;
        const channelRaw = typeof params?.channel === 'string' ? params.channel : 'tool_result';
        if (text === null) {
          throw Object.assign(new Error('Invalid params: text (string) is required'), {
            rpcCode: -32602,
          });
        }
        const parsedChannel = ScrubChannelSchema.safeParse(channelRaw);
        if (!parsedChannel.success) {
          throw Object.assign(new Error(`Invalid params: unsupported channel '${channelRaw}'`), {
            rpcCode: -32602,
          });
        }
        return scrubText(text, parsedChannel.data);
      }
      case 'security.validatePrompt': {
        const prompt = typeof params?.prompt === 'string' ? params.prompt : null;
        if (prompt === null) {
          throw Object.assign(new Error('Invalid params: prompt (string) is required'), {
            rpcCode: -32602,
          });
        }
        return enforceZeroSecretPrompt(prompt);
      }
      default:
        throw Object.assign(new Error(`Method not found: ${method}`), { rpcCode: -32601 });
    }
  };

  const wss = new WebSocketServer({ noServer: true });
  const clients = new Set<WebSocket>();

  const server = http.createServer(async (req, res) => {
    if (!timingSafeBearerMatch(req.headers.authorization, options.token)) {
      sendJson(res, 401, { error: 'Unauthorized' });
      return;
    }

    const url = req.url ?? '/';

    if (req.method === 'GET' && url === '/health') {
      sendJson(res, 200, buildHealth());
      return;
    }

    if (req.method === 'POST' && url === '/rpc') {
      try {
        const body = await readJsonBody(req);
        const parsed = RpcRequestSchema.safeParse(body);
        if (!parsed.success) {
          const errResp: RpcResponse = {
            jsonrpc: '2.0',
            id: null,
            error: {
              code: -32600,
              message: 'Invalid Request',
              data: parsed.error.flatten(),
            },
          };
          sendJson(res, 400, errResp);
          return;
        }

        const { id, method, params } = parsed.data;
        try {
          const result = await handleRpcMethod(method, params, () => {
            void closeAll();
          });
          const okResp: RpcResponse = {
            jsonrpc: '2.0',
            id,
            result,
          };
          sendJson(res, 200, okResp);
        } catch (err) {
          const rpcCode =
            typeof err === 'object' && err !== null && 'rpcCode' in err
              ? Number((err as { rpcCode: unknown }).rpcCode)
              : -32603;
          const message = err instanceof Error ? err.message : 'Internal error';
          const errResp: RpcResponse = {
            jsonrpc: '2.0',
            id,
            error: { code: rpcCode, message },
          };
          sendJson(res, 200, errResp);
        }
      } catch {
        const errResp: RpcResponse = {
          jsonrpc: '2.0',
          id: null,
          error: { code: -32700, message: 'Parse error' },
        };
        sendJson(res, 400, errResp);
      }
      return;
    }

    sendJson(res, 404, { error: 'Not Found' });
  });

  const closeAll = (): Promise<void> =>
    new Promise((resolve) => {
      for (const client of clients) {
        client.close(1001, 'Server shutting down');
      }
      wss.close(() => {
        server.close(() => resolve());
      });
    });

  server.on('upgrade', (req, socket, head) => {
    if (req.url !== '/ws' || !timingSafeBearerMatch(req.headers.authorization, options.token)) {
      socket.write('HTTP/1.1 401 Unauthorized\r\n\r\n');
      socket.destroy();
      return;
    }

    wss.handleUpgrade(req, socket, head, (ws) => {
      clients.add(ws);
      ws.on('close', () => clients.delete(ws));
      ws.send(JSON.stringify({ type: 'engine.connected', health: buildHealth() }));
    });
  });

  await new Promise<void>((resolve, reject) => {
    server.once('error', reject);
    server.listen(options.port, host, () => resolve());
  });

  const address = server.address();
  const actualPort = typeof address === 'object' && address !== null ? address.port : options.port;

  return {
    port: actualPort,
    close: closeAll,
  };
}

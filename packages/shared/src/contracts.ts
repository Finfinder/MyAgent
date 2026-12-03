import { z } from 'zod';

/**
 * Health check response returned by the TypeScript orchestration sidecar.
 */
export const EngineHealthSchema = z.object({
  status: z.enum(['ok', 'degraded']),
  version: z.string(),
  pid: z.number().int().positive(),
  uptimeSeconds: z.number().nonnegative(),
  dataDir: z.string(),
  timestamp: z.string(),
});

export type EngineHealth = z.infer<typeof EngineHealthSchema>;

/**
 * Standard JSON-RPC 2.0 request envelope for Rust <-> Sidecar communication.
 */
export const RpcRequestSchema = z.object({
  jsonrpc: z.literal('2.0'),
  id: z.union([z.string(), z.number()]),
  method: z.string().min(1),
  params: z.record(z.unknown()).optional(),
});

export type RpcRequest = z.infer<typeof RpcRequestSchema>;

/**
 * Standard JSON-RPC 2.0 response envelope.
 */
export const RpcResponseSchema = z.object({
  jsonrpc: z.literal('2.0'),
  id: z.union([z.string(), z.number(), z.null()]),
  result: z.unknown().optional(),
  error: z
    .object({
      code: z.number().int(),
      message: z.string(),
      data: z.unknown().optional(),
    })
    .optional(),
});

export type RpcResponse = z.infer<typeof RpcResponseSchema>;

/**
 * Sidecar supervisor state reported by Rust Core to the UI.
 */
export const SidecarStatusSchema = z.object({
  running: z.boolean(),
  port: z.number().int().nonnegative(),
  pid: z.number().int().nullable(),
  restartCount: z.number().int().nonnegative(),
  lastError: z.string().nullable(),
});

export type SidecarStatus = z.infer<typeof SidecarStatusSchema>;

/**
 * Supported UI languages from Day 1.
 */
export const SupportedLanguageSchema = z.enum(['pl', 'en']);
export type SupportedLanguage = z.infer<typeof SupportedLanguageSchema>;

/**
 * Default language for AI responses and memory consolidation.
 */
export const AiResponseLanguageSchema = z.enum(['auto', 'pl', 'en']);
export type AiResponseLanguage = z.infer<typeof AiResponseLanguageSchema>;

/**
 * Persisted language preferences stored in SQLite app_preferences.
 */
export const LanguagePreferencesSchema = z.object({
  uiLanguage: SupportedLanguageSchema,
  aiLanguage: AiResponseLanguageSchema,
});
export type LanguagePreferences = z.infer<typeof LanguagePreferencesSchema>;

/**
 * Core navigation tab identifiers in default Unsloth-inspired order.
 */
export const CoreNavTabIdSchema = z.enum([
  'models',
  'chats',
  'projects',
  'images',
  'video',
  'translator',
  'rag',
  'agents',
  'kanban',
  'settings',
]);
export type CoreNavTabId = z.infer<typeof CoreNavTabIdSchema>;

/**
 * Persisted sidebar layout state (order, hidden tabs, compact/collapsed mode).
 */
export const SidebarLayoutSchema = z.object({
  order: z.array(z.string().min(1)),
  hiddenIds: z.array(z.string().min(1)),
  collapsed: z.boolean(),
});
export type SidebarLayout = z.infer<typeof SidebarLayoutSchema>;

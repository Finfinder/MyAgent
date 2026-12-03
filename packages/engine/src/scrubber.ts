import {
  ScrubChannelSchema,
  ScrubResultSchema,
  type ScrubChannel,
  type ScrubResult,
} from '@myagent/shared';

export interface VaultHandleRef {
  raw: string;
  id: string;
  field: string | null;
}

export interface PromptPolicyResult {
  safePrompt: string;
  hadLeaks: boolean;
  redactionCount: number;
  matchedCategories: string[];
  referencedHandles: VaultHandleRef[];
}

const VAULT_HANDLE_RE = /vault:\/\/([A-Za-z0-9_-]+)(?:#([A-Za-z0-9_.-]+))?/g;
const SAFE_PLACEHOLDER_FULL_RE =
  /^(?:vault:\/\/[A-Za-z0-9_-]+(?:#[A-Za-z0-9_.-]+)?|\[REDACTED:(?:vault:\/\/[A-Za-z0-9_-]+(?:#[A-Za-z0-9_.-]+)?|[a-z0-9_]+)\])$/;
const PEM_PRIVATE_KEY_RE =
  /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----/g;
const PEM_PRIVATE_KEY_UNTERMINATED_RE = /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*$/g;
const URL_CREDENTIALS_RE = /\b(https?|wss?|ftp|imaps?|smtps?):\/\/([^/\s:@]+):([^/\s@]+)@/gi;
const AUTH_HEADER_RE =
  /(authorization["']?\s*[:=]\s*["']?(?:bearer|basic|token)\s+)([^\s"';,\r\n]+)/gi;
const GENERIC_SECRET_KV_RE =
  /\b(api[_-]?key|access[_-]?token|refresh[_-]?token|client[_-]?secret|password|passwd|secret[_-]?key|private[_-]?key|totp[_-]?seed)(["']?\s*[:=]\s*)("([^"\r\n]{4,})"|'([^'\r\n]{4,})'|((?:[^\s,;'"}[\]]|\[[^\s,;'"}[\]]*\])+(?:\[[^\s,;'"}[\]]*)?|\[[^\s,;'"}[\]]+))/gi;

const SIMPLE_PATTERN_RULES: ReadonlyArray<{
  category: string;
  regex: RegExp;
  replacement: string;
}> = [
  {
    category: 'anthropic_key',
    regex: /\bsk-ant-[A-Za-z0-9_-]{20,}\b/g,
    replacement: '[REDACTED:anthropic_key]',
  },
  {
    category: 'openai_key',
    regex: /\bsk-(?:proj-|svcacct-|live-)?[A-Za-z0-9_-]{20,}\b/g,
    replacement: '[REDACTED:openai_key]',
  },
  {
    category: 'github_token',
    regex: /\b(?:(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b/g,
    replacement: '[REDACTED:github_token]',
  },
  {
    category: 'aws_access_key',
    regex: /\b(?:AKIA|ASIA)[0-9A-Z]{16}\b/g,
    replacement: '[REDACTED:aws_access_key]',
  },
  {
    category: 'google_api_key',
    regex: /\bAIza[0-9A-Za-z_-]{35}\b/g,
    replacement: '[REDACTED:google_api_key]',
  },
  {
    category: 'huggingface_token',
    regex: /\bhf_[A-Za-z0-9]{20,}\b/g,
    replacement: '[REDACTED:huggingface_token]',
  },
  {
    category: 'slack_token',
    regex: /\bxox[baprs]-[A-Za-z0-9-]{10,}\b/g,
    replacement: '[REDACTED:slack_token]',
  },
  {
    category: 'jwt_token',
    regex: /\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b/g,
    replacement: '[REDACTED:jwt_token]',
  },
];

/**
 * Exempts ONLY complete valid opaque `vault://<id>` handles or generated `[REDACTED:...]`
 * markers — never values that only start with a safe-looking prefix followed by plaintext.
 */
function isSafePlaceholder(value: string): boolean {
  return SAFE_PLACEHOLDER_FULL_RE.test(value);
}

/**
 * Extracts opaque `vault://<id>` and `vault://<id>#<field>` handles referenced in a prompt or tool payload.
 */
export function extractVaultHandles(text: string): VaultHandleRef[] {
  const handles: VaultHandleRef[] = [];
  VAULT_HANDLE_RE.lastIndex = 0;
  let match: RegExpExecArray | null = VAULT_HANDLE_RE.exec(text);
  while (match !== null) {
    const id = match[1];
    if (id !== undefined) {
      handles.push({
        raw: match[0],
        id,
        field: match[2] ?? null,
      });
    }
    match = VAULT_HANDLE_RE.exec(text);
  }
  return handles;
}

/**
 * Defense-in-depth TypeScript Secret Scrubber for the orchestration sidecar.
 * Masks leaked credentials in terminal outputs, browser snapshots, HTTP responses,
 * tool results, and prompts while keeping complete opaque `vault://<id>` handles intact.
 */
export function scrubText(input: string, channel?: ScrubChannel): ScrubResult {
  if (channel !== undefined) {
    ScrubChannelSchema.parse(channel);
  }

  let redactionCount = 0;
  const categories = new Set<string>();
  let current = input;

  current = current.replace(PEM_PRIVATE_KEY_RE, () => {
    redactionCount += 1;
    categories.add('pem_private_key');
    return '[REDACTED:pem_private_key]';
  });

  current = current.replace(PEM_PRIVATE_KEY_UNTERMINATED_RE, () => {
    redactionCount += 1;
    categories.add('pem_private_key');
    return '[REDACTED:pem_private_key]';
  });

  current = current.replace(
    URL_CREDENTIALS_RE,
    (full: string, scheme: string, user: string, pass: string) => {
      if (isSafePlaceholder(pass)) {
        return full;
      }
      redactionCount += 1;
      categories.add('url_password');
      return `${scheme}://${user}:[REDACTED:url_password]@`;
    },
  );

  current = current.replace(AUTH_HEADER_RE, (full: string, prefix: string, token: string) => {
    if (isSafePlaceholder(token)) {
      return full;
    }
    redactionCount += 1;
    categories.add('auth_token');
    return `${prefix}[REDACTED:auth_token]`;
  });

  for (const rule of SIMPLE_PATTERN_RULES) {
    current = current.replace(rule.regex, () => {
      redactionCount += 1;
      categories.add(rule.category);
      return rule.replacement;
    });
  }

  current = current.replace(
    GENERIC_SECRET_KV_RE,
    (
      full: string,
      key: string,
      sep: string,
      _wrapped: string,
      doubleQuoted: string | undefined,
      singleQuoted: string | undefined,
      bare: string | undefined,
    ) => {
      const quote = doubleQuoted !== undefined ? '"' : singleQuoted !== undefined ? "'" : '';
      const value = doubleQuoted ?? singleQuoted ?? bare ?? '';
      if (value.length < 4 || isSafePlaceholder(value)) {
        return full;
      }
      redactionCount += 1;
      categories.add('secret_value');
      return `${key}${sep}${quote}[REDACTED:secret_value]${quote}`;
    },
  );

  return ScrubResultSchema.parse({
    scrubbedText: current,
    redactionCount,
    matchedCategories: Array.from(categories).sort(),
    matchedVaultHandles: [],
  });
}

/**
 * Enforces the Zero-Secret-in-Prompt policy before any message or tool result enters LLM context.
 */
export function enforceZeroSecretPrompt(prompt: string): PromptPolicyResult {
  const scrubbed = scrubText(prompt, 'llm_prompt');
  const referencedHandles = extractVaultHandles(scrubbed.scrubbedText);
  return {
    safePrompt: scrubbed.scrubbedText,
    hadLeaks: scrubbed.redactionCount > 0,
    redactionCount: scrubbed.redactionCount,
    matchedCategories: scrubbed.matchedCategories,
    referencedHandles,
  };
}

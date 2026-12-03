import { describe, expect, it } from 'vitest';
import { enforceZeroSecretPrompt, extractVaultHandles, scrubText } from '../src/scrubber.js';

describe('engine secret scrubber & zero-secret-in-prompt policy', () => {
  it('masks provider keys, auth headers, URL passwords, PEM keys, JWTs, and generic KV secrets', () => {
    const raw = [
      'OPENAI_API_KEY=sk-proj-1234567890ABCDEFGHIJKLMN',
      'ANTHROPIC=sk-ant-api03-1234567890ABCDEFGHIJKLMN',
      'GH=ghp_1234567890abcdefghij1234567890',
      'AWS=AKIAIOSFODNN7EXAMPLE',
      'Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcDEF1234567890',
      'URL=https://alice:TopSecretPass99@mail.example.com/inbox',
      '-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcw\n-----END PRIVATE KEY-----',
    ].join('\n');

    const res = scrubText(raw, 'terminal_stream');
    expect(res.redactionCount).toBeGreaterThanOrEqual(7);
    expect(res.scrubbedText).not.toContain('sk-proj-1234567890');
    expect(res.scrubbedText).not.toContain('sk-ant-api03-');
    expect(res.scrubbedText).not.toContain('ghp_1234567890');
    expect(res.scrubbedText).not.toContain('AKIAIOSFODNN7EXAMPLE');
    expect(res.scrubbedText).not.toContain('TopSecretPass99');
    expect(res.scrubbedText).not.toContain('MIIEvQIBADANBgkqhkiG9w0');
    expect(res.scrubbedText).not.toContain('eyJhbGciOiJIUzI1NiJ9');
    expect(res.matchedCategories).toContain('pem_private_key');
    expect(res.matchedCategories).toContain('url_password');
    expect(res.matchedCategories).toContain('openai_key');
  });

  it('preserves opaque vault://<id> handles while scrubbing leaked plaintext in LLM prompts', () => {
    const prompt = [
      'Use api_key=vault://entry-openai#apiKey and Authorization: Bearer vault://entry-gh',
      'Never leak sk-ant-api03-9999999999ABCDEFGHIJKLMN or password="PlaintextPassword!"',
    ].join('\n');

    const policy = enforceZeroSecretPrompt(prompt);
    expect(policy.hadLeaks).toBe(true);
    expect(policy.safePrompt).toContain('api_key=vault://entry-openai#apiKey');
    expect(policy.safePrompt).toContain('Authorization: Bearer vault://entry-gh');
    expect(policy.safePrompt).not.toContain('sk-ant-api03-9999999999');
    expect(policy.safePrompt).not.toContain('PlaintextPassword!');

    expect(policy.referencedHandles).toEqual([
      { raw: 'vault://entry-openai#apiKey', id: 'entry-openai', field: 'apiKey' },
      { raw: 'vault://entry-gh', id: 'entry-gh', field: null },
    ]);
    expect(extractVaultHandles(policy.safePrompt)).toHaveLength(2);
  });

  it('scrubs JSON-quoted credential keys, prefix-bypass values, and truncated PEM blocks', () => {
    const jsonPayload = '{"password":"PlaintextPassword!","api_key":"vault://safe-1#apiKey"}';
    const jsonPolicy = enforceZeroSecretPrompt(jsonPayload);
    expect(jsonPolicy.hadLeaks).toBe(true);
    expect(jsonPolicy.safePrompt).toBe(
      '{"password":"[REDACTED:secret_value]","api_key":"vault://safe-1#apiKey"}',
    );
    expect(() => JSON.parse(jsonPolicy.safePrompt)).not.toThrow();

    const bypassPayload = [
      'password="vault://entry actualPlaintextPassword!"',
      'password="[REDACTED]actualPlaintextPassword!"',
      'password=[REDACTED]actualPlaintextPassword!',
      'Authorization: Bearer vault://entry:leakedToken',
      '-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcw_truncated',
    ].join('\n');

    const bypassRes = scrubText(bypassPayload, 'http_response');
    expect(bypassRes.redactionCount).toBe(5);
    expect(bypassRes.scrubbedText).not.toContain('actualPlaintextPassword!');
    expect(bypassRes.scrubbedText).not.toContain('leakedToken');
    expect(bypassRes.scrubbedText).not.toContain('MIIEvQIBADANBgkqhkiG9w0');
    expect(bypassRes.scrubbedText).toContain('[REDACTED:pem_private_key]');
  });
});

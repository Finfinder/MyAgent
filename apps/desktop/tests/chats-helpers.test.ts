import { describe, expect, it } from 'vitest';
import {
  ChatAttachmentSchema,
  ChatConversationDetailSchema,
  ChatExportPayloadSchema,
  type ChatMessage,
} from '@myagent/shared';
import {
  findDeepestLeaf,
  resolveChatTurns,
  splitThinkContent,
} from '../src/components/chats/chatTreeHelpers';

function makeMsg(overrides: Partial<ChatMessage> & { id: string }): ChatMessage {
  return {
    conversationId: 'conv-1',
    parentId: null,
    role: 'user',
    content: '',
    reasoningContent: null,
    toolCalls: [],
    attachments: [],
    modelName: null,
    arenaSide: 'primary',
    promptTokens: null,
    completionTokens: null,
    tokensPerSec: null,
    status: 'completed',
    errorMessage: null,
    createdAt: '2026-12-05 02:00:00',
    ...overrides,
  };
}

describe('Chats tree branching & <think> helpers (#16)', () => {
  it('extracts closed and in-progress streaming <think> / <thought> blocks', () => {
    const closed = splitThinkContent('<think>Check constraints first.</think>\nFinal answer.');
    expect(closed.reasoning).toBe('Check constraints first.');
    expect(closed.content).toBe('Final answer.');
    expect(closed.isThinkingOpen).toBe(false);

    const streaming = splitThinkContent('<thought>Still thinking about math...', 'Prior step');
    expect(streaming.reasoning).toBe('Prior step\n\nStill thinking about math...');
    expect(streaming.content).toBe('');
    expect(streaming.isThinkingOpen).toBe(true);
  });

  it('resolves non-destructive edited branches, regenerations, and Split View Arena turns', () => {
    const messages: ChatMessage[] = [
      makeMsg({ id: 'u1', parentId: null, role: 'user', content: 'Branch 1 question' }),
      makeMsg({
        id: 'a1-primary',
        parentId: 'u1',
        role: 'assistant',
        arenaSide: 'primary',
        modelName: 'Qwen4-35B',
        content: 'Model A reply',
      }),
      makeMsg({
        id: 'a1-secondary',
        parentId: 'u1',
        role: 'assistant',
        arenaSide: 'secondary',
        modelName: 'Llama-3.3-8B',
        content: 'Model B reply',
      }),
      makeMsg({
        id: 'a1-regen',
        parentId: 'u1',
        role: 'assistant',
        arenaSide: 'primary',
        modelName: 'Qwen4-35B',
        content: 'Model A regenerated reply',
      }),
      makeMsg({ id: 'u2', parentId: null, role: 'user', content: 'Branch 2 edited question' }),
      makeMsg({
        id: 'a2',
        parentId: 'u2',
        role: 'assistant',
        arenaSide: 'primary',
        modelName: 'Qwen4-35B',
        content: 'Branch 2 answer',
      }),
    ];

    // Active leaf on branch 2
    const branch2Turns = resolveChatTurns(messages, 'a2');
    expect(branch2Turns).toHaveLength(1);
    expect(branch2Turns[0]?.userMessage.id).toBe('u2');
    expect(branch2Turns[0]?.userSiblings).toHaveLength(2);
    expect(branch2Turns[0]?.userSiblingIndex).toBe(1);
    expect(branch2Turns[0]?.primaryAssistant?.id).toBe('a2');

    // Switch back to branch 1 via findDeepestLeaf('u1')
    const leaf1 = findDeepestLeaf(messages, 'u1');
    expect(leaf1).toBe('a1-regen');
    const branch1Turns = resolveChatTurns(messages, leaf1);
    expect(branch1Turns).toHaveLength(1);
    expect(branch1Turns[0]?.userMessage.id).toBe('u1');
    expect(branch1Turns[0]?.userSiblingIndex).toBe(0);
    expect(branch1Turns[0]?.primarySiblings).toHaveLength(2);
    expect(branch1Turns[0]?.primaryAssistant?.id).toBe('a1-regen');
    expect(branch1Turns[0]?.secondaryAssistant?.id).toBe('a1-secondary');
  });

  it('validates shared chat detail, attachment, and export Zod schemas', () => {
    const att = ChatAttachmentSchema.parse({
      id: 'att-1',
      name: 'diagram.png',
      mimeType: 'image/png',
      kind: 'image',
      sizeBytes: 2048,
      dataUrl: 'data:image/png;base64,AAAA',
      textContent: null,
      language: null,
      lineCount: null,
    });
    expect(att.kind).toBe('image');

    const detail = ChatConversationDetailSchema.parse({
      conversation: {
        id: 'conv-1',
        title: 'Test chat',
        folderId: null,
        isPinned: true,
        modelConfigId: 'cfg-1',
        secondaryModelConfigId: 'cfg-2',
        splitViewEnabled: true,
        executionMode: 'sandbox',
        systemPrompt: 'Be concise.',
        activeLeafMessageId: 'a1',
        messageCount: 1,
        lastMessagePreview: 'Hello',
        createdAt: '2026-12-05 02:00:00',
        updatedAt: '2026-12-05 02:00:00',
      },
      messages: [makeMsg({ id: 'u1', content: 'Hello', attachments: [att] })],
    });
    expect(detail.conversation.splitViewEnabled).toBe(true);

    const exported = ChatExportPayloadSchema.parse({
      filename: 'test-chat.md',
      mimeType: 'text/markdown',
      content: '# Test chat',
    });
    expect(exported.filename).toBe('test-chat.md');
  });
});

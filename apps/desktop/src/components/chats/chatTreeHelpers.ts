import type { ChatMessage } from '@myagent/shared';

export interface SplitThinkResult {
  reasoning: string | null;
  content: string;
  isThinkingOpen: boolean;
}

/**
 * Extracts explicit reasoning content plus any inline `<think>...</think>` or `<thought>...</thought>`
 * blocks (including in-progress unclosed streaming blocks).
 */
export function splitThinkContent(
  rawContent: string,
  explicitReasoning?: string | null,
): SplitThinkResult {
  const reasoningParts: string[] = [];
  if (explicitReasoning && explicitReasoning.trim()) {
    reasoningParts.push(explicitReasoning.trim());
  }

  let content = rawContent;
  let isThinkingOpen = false;

  const closedRe = /<(?:think|thought)>([\s\S]*?)<\/(?:think|thought)>/gi;
  content = content.replace(closedRe, (_match, inner: string) => {
    const trimmed = inner.trim();
    if (trimmed) {
      reasoningParts.push(trimmed);
    }
    return '';
  });

  const openMatch = /<(?:think|thought)>([\s\S]*)$/i.exec(content);
  if (openMatch) {
    isThinkingOpen = true;
    const inner = (openMatch[1] ?? '').trim();
    if (inner) {
      reasoningParts.push(inner);
    }
    content = content.slice(0, openMatch.index);
  }

  const combinedReasoning = reasoningParts.join('\n\n').trim();
  return {
    reasoning: combinedReasoning ? combinedReasoning : null,
    content: content.trimStart(),
    isThinkingOpen,
  };
}

export interface ChatThreadTurn {
  userMessage: ChatMessage;
  userSiblings: ChatMessage[];
  userSiblingIndex: number;
  primaryAssistant: ChatMessage | null;
  primarySiblings: ChatMessage[];
  primarySiblingIndex: number;
  secondaryAssistant: ChatMessage | null;
  secondarySiblings: ChatMessage[];
  secondarySiblingIndex: number;
}

/**
 * Resolves a branch tree of ChatMessages into an ordered list of conversational turns
 * (user prompt + primary/secondary assistant replies with full sibling arrays for `< 1 / N >` branching).
 */
export function resolveChatTurns(
  allMessages: ChatMessage[],
  activeLeafId: string | null,
): ChatThreadTurn[] {
  if (allMessages.length === 0) {
    return [];
  }

  const byId = new Map<string, ChatMessage>();
  const childrenByParent = new Map<string, ChatMessage[]>();
  const ROOT_KEY = '__ROOT__';

  for (const msg of allMessages) {
    byId.set(msg.id, msg);
    const parentKey = msg.parentId ?? ROOT_KEY;
    const bucket = childrenByParent.get(parentKey);
    if (bucket) {
      bucket.push(msg);
    } else {
      childrenByParent.set(parentKey, [msg]);
    }
  }

  // Compute preferred child selection along the ancestor path of `activeLeafId`
  const preferredChildByParent = new Map<string, string>();
  const effectiveLeafId =
    activeLeafId && byId.has(activeLeafId)
      ? activeLeafId
      : (allMessages[allMessages.length - 1]?.id ?? null);

  if (effectiveLeafId) {
    const visited = new Set<string>();
    let cur: ChatMessage | undefined = byId.get(effectiveLeafId);
    while (cur && !visited.has(cur.id)) {
      visited.add(cur.id);
      const pKey = cur.parentId ?? ROOT_KEY;
      preferredChildByParent.set(pKey, cur.id);
      cur = cur.parentId ? byId.get(cur.parentId) : undefined;
    }
  }

  const turns: ChatThreadTurn[] = [];
  let currentParentKey = ROOT_KEY;
  const guardVisited = new Set<string>();

  while (true) {
    const siblings = (childrenByParent.get(currentParentKey) ?? []).filter(
      (m) => m.role === 'user',
    );
    if (siblings.length === 0) {
      break;
    }

    const preferredUserId = preferredChildByParent.get(currentParentKey);
    let userIdx = siblings.findIndex((m) => m.id === preferredUserId);
    if (userIdx === -1) {
      userIdx = siblings.length - 1;
    }
    const userMessage = siblings[userIdx];
    if (!userMessage || guardVisited.has(userMessage.id)) {
      break;
    }
    guardVisited.add(userMessage.id);

    const assistantChildren = (childrenByParent.get(userMessage.id) ?? []).filter(
      (m) => m.role === 'assistant',
    );
    const primarySiblings = assistantChildren.filter((m) => m.arenaSide !== 'secondary');
    const secondarySiblings = assistantChildren.filter((m) => m.arenaSide === 'secondary');

    const preferredAsstId = preferredChildByParent.get(userMessage.id);
    let primaryIdx = primarySiblings.findIndex((m) => m.id === preferredAsstId);
    if (primaryIdx === -1) {
      primaryIdx = primarySiblings.length - 1;
    }
    const primaryAssistant = primaryIdx >= 0 ? (primarySiblings[primaryIdx] ?? null) : null;

    let secondaryIdx = secondarySiblings.findIndex((m) => m.id === preferredAsstId);
    if (secondaryIdx === -1) {
      secondaryIdx = secondarySiblings.length - 1;
    }
    const secondaryAssistant = secondaryIdx >= 0 ? (secondarySiblings[secondaryIdx] ?? null) : null;

    turns.push({
      userMessage,
      userSiblings: siblings,
      userSiblingIndex: userIdx,
      primaryAssistant,
      primarySiblings,
      primarySiblingIndex: Math.max(0, primaryIdx),
      secondaryAssistant,
      secondarySiblings,
      secondarySiblingIndex: Math.max(0, secondaryIdx),
    });

    // Follow whichever assistant branch continues downward (preferred assistant first, else primary/secondary)
    const preferredAsst = assistantChildren.find((m) => m.id === preferredAsstId);
    const nextParent =
      (preferredAsst && (childrenByParent.get(preferredAsst.id)?.length ?? 0) > 0
        ? preferredAsst
        : null) ??
      (primaryAssistant && (childrenByParent.get(primaryAssistant.id)?.length ?? 0) > 0
        ? primaryAssistant
        : null) ??
      (secondaryAssistant && (childrenByParent.get(secondaryAssistant.id)?.length ?? 0) > 0
        ? secondaryAssistant
        : null);

    if (!nextParent) {
      break;
    }
    currentParentKey = nextParent.id;
  }

  return turns;
}

/**
 * Finds the deepest descendant leaf ID starting from a chosen message node,
 * so switching branches automatically displays that branch's full conversation continuation.
 */
export function findDeepestLeaf(allMessages: ChatMessage[], startMessageId: string): string {
  const childrenByParent = new Map<string, ChatMessage[]>();
  for (const m of allMessages) {
    if (!m.parentId) continue;
    const list = childrenByParent.get(m.parentId);
    if (list) {
      list.push(m);
    } else {
      childrenByParent.set(m.parentId, [m]);
    }
  }
  const visited = new Set<string>();
  let current = startMessageId;
  while (!visited.has(current)) {
    visited.add(current);
    const kids = childrenByParent.get(current);
    if (!kids || kids.length === 0) {
      break;
    }
    const preferredPrimary = [...kids].reverse().find((k) => k.arenaSide !== 'secondary');
    const next = preferredPrimary ?? kids[kids.length - 1];
    if (!next) break;
    current = next.id;
  }
  return current;
}

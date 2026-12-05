import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  Bot,
  Check,
  ChevronLeft,
  ChevronRight,
  Columns2,
  Copy,
  Download,
  FileCode2,
  FileText,
  Image as ImageIcon,
  Paperclip,
  Pencil,
  RefreshCw,
  Send,
  Shield,
  SlidersHorizontal,
  Sparkles,
  Square,
  Terminal,
  User,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  ChatAttachmentSchema,
  ChatConversationDetailSchema,
  ChatConversationSchema,
  ChatExportPayloadSchema,
  ChatFolderSchema,
  ChatSearchHitSchema,
  ChatSendResultSchema,
  ChatStreamStatusSchema,
  LlamaModelConfigSchema,
  LlamaSlotStatusSchema,
  type ChatAttachment,
  type ChatConversation,
  type ChatConversationDetail,
  type ChatExecutionMode,
  type ChatExportFormat,
  type ChatExportPayload,
  type ChatFolder,
  type ChatMessage,
  type ChatSearchHit,
  type ChatSendResult,
  type ChatStreamStatus,
  type LlamaModelConfig,
  type LlamaSlotStatus,
} from '@myagent/shared';
import { ChatSidebar } from './ChatSidebar';
import { findDeepestLeaf, resolveChatTurns, splitThinkContent } from './chatTreeHelpers';
import { MessageRenderer } from './MessageRenderer';
import { ThinkingBlock } from './ThinkingBlock';
import { ToolCallCard } from './ToolCallCard';

interface ChatsWorkspaceProps {
  onNavigateTab?: (tabId: string) => void;
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  let binary = '';
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

function triggerFileDownload(payload: ChatExportPayload): void {
  const blob = new Blob([payload.content], { type: payload.mimeType });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = payload.filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

export function ChatsWorkspace({ onNavigateTab }: ChatsWorkspaceProps) {
  const { t } = useTranslation(['chats', 'nav']);

  // Folders, conversations, and FTS5 search
  const [folders, setFolders] = useState<ChatFolder[]>([]);
  const [conversations, setConversations] = useState<ChatConversation[]>([]);
  const [selectedFolderId, setSelectedFolderId] = useState<string | null>(null);
  const [activeConversationId, setActiveConversationId] = useState<string | null>(null);
  const [detail, setDetail] = useState<ChatConversationDetail | null>(null);
  const [activeLeafId, setActiveLeafId] = useState<string | null>(null);

  const [searchQuery, setSearchQuery] = useState('');
  const [searchHits, setSearchHits] = useState<ChatSearchHit[]>([]);

  // Available llama-server model configs & running slots
  const [modelConfigs, setModelConfigs] = useState<LlamaModelConfig[]>([]);
  const [slots, setSlots] = useState<LlamaSlotStatus[]>([]);

  // Live streaming state overlay keyed by messageId
  const [liveStreams, setLiveStreams] = useState<Record<string, ChatStreamStatus>>({});

  // Composer & UI controls
  const [draft, setDraft] = useState('');
  const [attachments, setAttachments] = useState<ChatAttachment[]>([]);
  const [editingMessageId, setEditingMessageId] = useState<string | null>(null);
  const [editingText, setEditingText] = useState('');
  const [copiedMsgId, setCopiedMsgId] = useState<string | null>(null);
  const [systemPromptOpen, setSystemPromptOpen] = useState(false);
  const [systemPromptDraft, setSystemPromptDraft] = useState('');
  const [exportMenuOpen, setExportMenuOpen] = useState(false);
  const [exportNotice, setExportNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const exportMenuRef = useRef<HTMLDivElement | null>(null);
  const threadEndRef = useRef<HTMLDivElement | null>(null);

  // Close export popover on outside click
  useEffect(() => {
    const onPointerDown = (e: MouseEvent) => {
      if (exportMenuRef.current && !exportMenuRef.current.contains(e.target as Node)) {
        setExportMenuOpen(false);
      }
    };
    window.addEventListener('mousedown', onPointerDown);
    return () => window.removeEventListener('mousedown', onPointerDown);
  }, []);

  const refreshSidebarData = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [rawFolders, rawConvs, rawConfigs, rawSlots] = await Promise.all([
        invoke<ChatFolder[]>('list_chat_folders'),
        invoke<ChatConversation[]>('list_chat_conversations', { folderId: null }),
        invoke<LlamaModelConfig[]>('list_llama_model_configs'),
        invoke<LlamaSlotStatus[]>('list_llama_slots'),
      ]);
      setFolders(rawFolders.map((f) => ChatFolderSchema.parse(f)));
      const parsedConvs = rawConvs.map((c) => ChatConversationSchema.parse(c));
      setConversations(parsedConvs);
      setModelConfigs(rawConfigs.map((c) => LlamaModelConfigSchema.parse(c)));
      setSlots(rawSlots.map((s) => LlamaSlotStatusSchema.parse(s)));
      setActiveConversationId((cur) => {
        if (cur && parsedConvs.some((c) => c.id === cur)) {
          return cur;
        }
        return parsedConvs[0]?.id ?? null;
      });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const loadConversationDetail = useCallback(
    async (convId: string, preferredLeaf?: string | null) => {
      if (!isTauriRuntime()) return;
      try {
        const raw = await invoke<ChatConversationDetail>('get_chat_conversation_detail', {
          conversationId: convId,
        });
        const parsed = ChatConversationDetailSchema.parse(raw);
        setDetail(parsed);
        setSystemPromptDraft(parsed.conversation.systemPrompt ?? '');
        const nextLeaf =
          preferredLeaf ??
          parsed.conversation.activeLeafMessageId ??
          parsed.messages[parsed.messages.length - 1]?.id ??
          null;
        setActiveLeafId(nextLeaf);
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      }
    },
    [],
  );

  // Initial load
  useEffect(() => {
    void refreshSidebarData();
  }, [refreshSidebarData]);

  // Load detail when activeConversationId changes
  useEffect(() => {
    if (activeConversationId) {
      void loadConversationDetail(activeConversationId);
    } else {
      setDetail(null);
      setActiveLeafId(null);
    }
  }, [activeConversationId, loadConversationDetail]);

  // Debounced SQLite FTS5 search
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const trimmed = searchQuery.trim();
    if (!trimmed) {
      setSearchHits([]);
      return;
    }
    const timer = window.setTimeout(async () => {
      try {
        const raw = await invoke<ChatSearchHit[]>('search_chat_messages', {
          query: trimmed,
          limit: 30,
        });
        setSearchHits(raw.map((h) => ChatSearchHitSchema.parse(h)));
      } catch {
        // Non-fatal
      }
    }, 200);
    return () => window.clearTimeout(timer);
  }, [searchQuery]);

  // Listen to Tauri `chat-stream-event` (live desktop streaming) + poll fallback for mocks/resilience
  const hasStreamingMessage = useMemo(() => {
    const streamActive = Object.values(liveStreams).some((s) => s.status === 'streaming');
    const dbActive = detail?.messages.some((m) => m.status === 'streaming') ?? false;
    return streamActive || dbActive;
  }, [liveStreams, detail]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let unlisten: (() => void) | null = null;
    const setup = async () => {
      try {
        unlisten = await listen<ChatStreamStatus>('chat-stream-event', (event) => {
          const parsed = ChatStreamStatusSchema.parse(event.payload);
          setLiveStreams((prev) => ({ ...prev, [parsed.messageId]: parsed }));
          if (parsed.status !== 'streaming' && parsed.conversationId === activeConversationId) {
            void loadConversationDetail(parsed.conversationId);
            void refreshSidebarData();
          }
        });
      } catch {
        // Event bridge unavailable (e.g. Playwright mock) — polling fallback below handles updates
      }
    };
    void setup();
    return () => {
      unlisten?.();
    };
  }, [activeConversationId, loadConversationDetail, refreshSidebarData]);

  useEffect(() => {
    if (!isTauriRuntime() || !hasStreamingMessage || !activeConversationId) return;
    let active = true;
    const interval = window.setInterval(async () => {
      try {
        const raw = await invoke<ChatStreamStatus[]>('list_chat_streams', {
          conversationId: activeConversationId,
        });
        if (!active) return;
        const parsed = raw.map((s) => ChatStreamStatusSchema.parse(s));
        const nextMap: Record<string, ChatStreamStatus> = {};
        let anyFinished = false;
        for (const s of parsed) {
          nextMap[s.messageId] = s;
          if (s.status !== 'streaming') {
            anyFinished = true;
          }
        }
        setLiveStreams((prev) => ({ ...prev, ...nextMap }));
        if (anyFinished || parsed.every((s) => s.status !== 'streaming')) {
          await loadConversationDetail(activeConversationId);
          await refreshSidebarData();
        }
      } catch {
        // Non-fatal
      }
    }, 250);
    return () => {
      active = false;
      window.clearInterval(interval);
    };
  }, [hasStreamingMessage, activeConversationId, loadConversationDetail, refreshSidebarData]);

  // Merge DB messages with live SSE stream overlays
  const mergedMessages = useMemo<ChatMessage[]>(() => {
    if (!detail) return [];
    return detail.messages.map((msg) => {
      const live = liveStreams[msg.id];
      if (!live) return msg;
      // Only overlay if stream is actively streaming or DB hasn't caught up yet
      if (msg.status === 'streaming' || live.status === 'streaming') {
        return {
          ...msg,
          content: live.content,
          reasoningContent: live.reasoningContent,
          toolCalls: live.toolCalls,
          promptTokens: live.promptTokens,
          completionTokens: live.completionTokens,
          tokensPerSec: live.tokensPerSec,
          status: live.status,
          errorMessage: live.errorMessage,
        };
      }
      return msg;
    });
  }, [detail, liveStreams]);

  const turns = useMemo(
    () => resolveChatTurns(mergedMessages, activeLeafId),
    [mergedMessages, activeLeafId],
  );

  // Auto-scroll to bottom when new messages stream in
  useEffect(() => {
    threadEndRef.current?.scrollIntoView({ behavior: 'smooth', block: 'end' });
  }, [turns.length, hasStreamingMessage]);

  const activeConversation = detail?.conversation ?? null;
  const runningSlotIds = useMemo(
    () => new Set(slots.filter((s) => s.state === 'running').map((s) => s.configId)),
    [slots],
  );

  const defaultPrimaryModelId =
    activeConversation?.modelConfigId ??
    slots.find((s) => s.state === 'running')?.configId ??
    modelConfigs[0]?.id ??
    null;

  const defaultSecondaryModelId =
    activeConversation?.secondaryModelConfigId ??
    slots.find((s) => s.state === 'running' && s.configId !== defaultPrimaryModelId)?.configId ??
    modelConfigs.find((c) => c.id !== defaultPrimaryModelId)?.id ??
    defaultPrimaryModelId;

  // Handlers
  const ensureConversation = async (): Promise<ChatConversation> => {
    if (activeConversation) return activeConversation;
    const created = ChatConversationSchema.parse(
      await invoke<ChatConversation>('create_chat_conversation', {
        title: t('chats:newChat'),
        folderId: selectedFolderId,
        modelConfigId: defaultPrimaryModelId,
        secondaryModelConfigId: defaultSecondaryModelId,
        splitViewEnabled: false,
        executionMode: 'sandbox',
        systemPrompt: null,
      }),
    );
    setActiveConversationId(created.id);
    await refreshSidebarData();
    return created;
  };

  const handleNewChat = async () => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      const created = ChatConversationSchema.parse(
        await invoke<ChatConversation>('create_chat_conversation', {
          title: t('chats:newChat'),
          folderId: selectedFolderId,
          modelConfigId: defaultPrimaryModelId,
          secondaryModelConfigId: defaultSecondaryModelId,
          splitViewEnabled: activeConversation?.splitViewEnabled ?? false,
          executionMode: activeConversation?.executionMode ?? 'sandbox',
          systemPrompt: null,
        }),
      );
      setActiveConversationId(created.id);
      await refreshSidebarData();
      await loadConversationDetail(created.id);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleUpdateConversation = async (
    convId: string,
    patch: Record<string, unknown>,
  ): Promise<void> => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      const updated = ChatConversationSchema.parse(
        await invoke<ChatConversation>('update_chat_conversation', { id: convId, patch }),
      );
      setConversations((prev) => prev.map((c) => (c.id === updated.id ? updated : c)));
      setDetail((prev) =>
        prev && prev.conversation.id === updated.id ? { ...prev, conversation: updated } : prev,
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCreateFolder = async (name: string) => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      await invoke<ChatFolder>('create_chat_folder', { name, color: 'indigo' });
      await refreshSidebarData();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDeleteFolder = async (folderId: string) => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      await invoke<boolean>('delete_chat_folder', { id: folderId });
      if (selectedFolderId === folderId) {
        setSelectedFolderId(null);
      }
      await refreshSidebarData();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDeleteConversation = async (convId: string) => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      await invoke<boolean>('delete_chat_conversation', { id: convId });
      if (activeConversationId === convId) {
        setActiveConversationId(null);
      }
      await refreshSidebarData();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSelectBranchNode = async (nodeId: string) => {
    const leaf = findDeepestLeaf(mergedMessages, nodeId);
    setActiveLeafId(leaf);
    if (activeConversation) {
      await handleUpdateConversation(activeConversation.id, { activeLeafMessageId: leaf });
    }
  };

  const handleSendMessage = async (override?: {
    parentId: string | null;
    content: string;
    attachments: ChatAttachment[];
  }) => {
    if (!isTauriRuntime()) return;
    const contentToSend = (override ? override.content : draft).trim();
    const attsToSend = override ? override.attachments : attachments;
    if (!contentToSend && attsToSend.length === 0) return;

    setError(null);
    try {
      const conv = await ensureConversation();
      // Determine parentId: for normal send, attach to the currently selected active assistant leaf
      const lastTurn = turns[turns.length - 1];
      const defaultParentId = override
        ? override.parentId
        : (activeLeafId ??
          lastTurn?.primaryAssistant?.id ??
          lastTurn?.secondaryAssistant?.id ??
          lastTurn?.userMessage.id ??
          null);

      if (!override) {
        setDraft('');
        setAttachments([]);
      }

      const result = ChatSendResultSchema.parse(
        await invoke<ChatSendResult>('send_chat_message', {
          request: {
            conversationId: conv.id,
            parentId: defaultParentId,
            content: contentToSend,
            attachments: attsToSend,
            modelConfigId: conv.modelConfigId ?? defaultPrimaryModelId,
            secondaryModelConfigId: conv.secondaryModelConfigId ?? defaultSecondaryModelId,
            splitViewEnabled: conv.splitViewEnabled,
          },
        }),
      );

      const nextLeaf = result.assistantMessages[0]?.id ?? result.userMessage.id;
      await loadConversationDetail(conv.id, nextLeaf);
      await refreshSidebarData();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSaveEditBranch = async (originalUserMessage: ChatMessage) => {
    const trimmed = editingText.trim();
    if (!trimmed) return;
    setEditingMessageId(null);
    await handleSendMessage({
      parentId: originalUserMessage.parentId,
      content: trimmed,
      attachments: originalUserMessage.attachments,
    });
  };

  const handleRegenerate = async (assistantMessage: ChatMessage) => {
    if (!isTauriRuntime() || !activeConversation) return;
    setError(null);
    try {
      const result = ChatSendResultSchema.parse(
        await invoke<ChatSendResult>('regenerate_chat_message', {
          conversationId: activeConversation.id,
          targetMessageId: assistantMessage.id,
          modelConfigId:
            assistantMessage.arenaSide === 'secondary'
              ? activeConversation.secondaryModelConfigId
              : activeConversation.modelConfigId,
        }),
      );
      const nextLeaf = result.assistantMessages[0]?.id ?? activeLeafId;
      await loadConversationDetail(activeConversation.id, nextLeaf);
      await refreshSidebarData();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleStopStreaming = async () => {
    if (!isTauriRuntime() || !activeConversation) return;
    try {
      await invoke<number>('stop_conversation_chat_streams', {
        conversationId: activeConversation.id,
      });
      await loadConversationDetail(activeConversation.id);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleNativeAttach = async () => {
    if (!isTauriRuntime()) return;
    setError(null);
    try {
      const picked = await invoke<ChatAttachment[]>('pick_chat_attachments');
      const parsed = picked.map((a) => ChatAttachmentSchema.parse(a));
      if (parsed.length > 0) {
        setAttachments((prev) => [...prev, ...parsed]);
      }
    } catch {
      // Fallback to HTML file input if native picker is unavailable
      fileInputRef.current?.click();
    }
  };

  const handleWebFileInputChange = async (files: FileList | null) => {
    if (!files || files.length === 0 || !isTauriRuntime()) return;
    setError(null);
    try {
      const added: ChatAttachment[] = [];
      for (const file of Array.from(files)) {
        const buf = await file.arrayBuffer();
        const base64Data = arrayBufferToBase64(buf);
        const parsed = ChatAttachmentSchema.parse(
          await invoke<ChatAttachment>('parse_chat_attachment', {
            name: file.name,
            mimeType: file.type || null,
            base64Data,
          }),
        );
        added.push(parsed);
      }
      setAttachments((prev) => [...prev, ...added]);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (fileInputRef.current) {
        fileInputRef.current.value = '';
      }
    }
  };

  const handleExport = async (format: ChatExportFormat) => {
    if (!isTauriRuntime() || !activeConversation) return;
    setExportMenuOpen(false);
    setError(null);
    try {
      const payload = ChatExportPayloadSchema.parse(
        await invoke<ChatExportPayload>('export_chat_conversation', {
          conversationId: activeConversation.id,
          format,
          activeLeafId,
        }),
      );
      triggerFileDownload(payload);
      setExportNotice(t('chats:toolbar.exportedNotice', { filename: payload.filename }));
      window.setTimeout(() => setExportNotice(null), 4000);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCopyMessage = async (msg: ChatMessage) => {
    try {
      await navigator.clipboard.writeText(msg.content);
      setCopiedMsgId(msg.id);
      window.setTimeout(() => setCopiedMsgId(null), 1600);
    } catch {
      // Clipboard unavailable
    }
  };

  const renderAssistantCard = (
    msg: ChatMessage,
    siblings: ChatMessage[],
    siblingIndex: number,
    arenaSideBadge?: 'primary' | 'secondary',
  ) => {
    const parsedThink = splitThinkContent(msg.content, msg.reasoningContent);
    const isStreaming = msg.status === 'streaming';
    const isSelectedArenaBranch = arenaSideBadge !== undefined && activeLeafId === msg.id;

    return (
      <div
        key={msg.id}
        data-testid={
          arenaSideBadge ? `arena-card-${arenaSideBadge}` : `assistant-message-${msg.id}`
        }
        className={`flex flex-col rounded-2xl border p-4 transition-colors ${
          isSelectedArenaBranch
            ? 'border-emerald-500/50 bg-emerald-500/5 dark:border-emerald-500/40 dark:bg-emerald-950/15'
            : 'border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900/70'
        }`}
      >
        {/* Header */}
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs">
          <div className="flex items-center gap-2">
            <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-indigo-500/15 text-indigo-600 dark:text-indigo-400">
              <Bot className="h-3.5 w-3.5" />
            </div>
            <span className="font-semibold text-zinc-900 dark:text-white">
              {msg.modelName ?? t('chats:messages.assistantLabel')}
            </span>
            {arenaSideBadge && (
              <span
                className={`rounded-full px-2 py-0.5 text-[10px] font-semibold ${
                  arenaSideBadge === 'primary'
                    ? 'bg-indigo-500/15 text-indigo-700 dark:text-indigo-300'
                    : 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-300'
                }`}
              >
                {arenaSideBadge === 'primary'
                  ? t('chats:messages.arenaModelABadge')
                  : t('chats:messages.arenaModelBBadge')}
              </span>
            )}
            {isStreaming && (
              <span className="inline-flex items-center gap-1 rounded-full bg-indigo-500/10 px-2 py-0.5 text-[10px] font-medium text-indigo-600 dark:text-indigo-300">
                <Sparkles className="h-3 w-3 animate-pulse" />
                {t('chats:messages.streamingLabel')}
              </span>
            )}
            {msg.status === 'stopped' && (
              <span className="rounded-full bg-amber-500/15 px-2 py-0.5 text-[10px] font-medium text-amber-700 dark:text-amber-300">
                {t('chats:messages.stoppedBadge')}
              </span>
            )}
          </div>

          <div className="flex items-center gap-2 font-mono text-[10px] text-zinc-500 dark:text-zinc-400">
            {msg.tokensPerSec !== null && (
              <span>{t('chats:messages.tokensPerSec', { tps: msg.tokensPerSec.toFixed(1) })}</span>
            )}
            {msg.completionTokens !== null && (
              <span>{t('chats:messages.tokensCount', { count: msg.completionTokens })}</span>
            )}
          </div>
        </div>

        {/* Collapsible <think> / Reasoning Block */}
        {parsedThink.reasoning && (
          <ThinkingBlock
            reasoning={parsedThink.reasoning}
            isStreaming={isStreaming && (parsedThink.isThinkingOpen || !parsedThink.content)}
          />
        )}

        {/* Tool-Call Visualization Cards */}
        {msg.toolCalls.length > 0 && (
          <div className="my-1 space-y-1">
            {msg.toolCalls.map((tc) => (
              <ToolCallCard key={tc.id} toolCall={tc} />
            ))}
          </div>
        )}

        {/* Rich Markdown + Syntax Highlight + KaTeX + Mermaid Content */}
        {parsedThink.content && <MessageRenderer content={parsedThink.content} />}

        {/* Error Alert */}
        {msg.status === 'error' && msg.errorMessage && (
          <div
            role="alert"
            className="mt-2 rounded-xl border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-xs text-rose-700 dark:text-rose-300"
          >
            {msg.errorMessage}
          </div>
        )}

        {/* Footer Actions: Branch switcher, Copy, Regenerate, Arena Winner */}
        <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-zinc-200/70 pt-2 dark:border-zinc-800/80">
          <div className="flex items-center gap-1">
            {siblings.length > 1 && (
              <div
                data-testid="branch-switcher-assistant"
                className="mr-1 inline-flex items-center gap-1 rounded-lg border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 text-[11px] font-mono text-zinc-600 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300"
              >
                <button
                  type="button"
                  disabled={siblingIndex <= 0}
                  onClick={() => {
                    const prev = siblings[siblingIndex - 1];
                    if (prev) void handleSelectBranchNode(prev.id);
                  }}
                  aria-label={t('chats:messages.prevBranch')}
                  className="rounded p-0.5 hover:bg-zinc-200 disabled:opacity-30 dark:hover:bg-zinc-700"
                >
                  <ChevronLeft className="h-3 w-3" />
                </button>
                <span>
                  {t('chats:messages.branchIndicator', {
                    current: siblingIndex + 1,
                    total: siblings.length,
                  })}
                </span>
                <button
                  type="button"
                  disabled={siblingIndex >= siblings.length - 1}
                  onClick={() => {
                    const next = siblings[siblingIndex + 1];
                    if (next) void handleSelectBranchNode(next.id);
                  }}
                  aria-label={t('chats:messages.nextBranch')}
                  className="rounded p-0.5 hover:bg-zinc-200 disabled:opacity-30 dark:hover:bg-zinc-700"
                >
                  <ChevronRight className="h-3 w-3" />
                </button>
              </div>
            )}

            <button
              type="button"
              onClick={() => void handleCopyMessage(msg)}
              title={t('chats:messages.copyMessage')}
              className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-100"
            >
              {copiedMsgId === msg.id ? (
                <>
                  <Check className="h-3 w-3 text-emerald-500" />
                  <span>{t('chats:messages.copied')}</span>
                </>
              ) : (
                <>
                  <Copy className="h-3 w-3" />
                  <span>{t('chats:messages.copyMessage')}</span>
                </>
              )}
            </button>

            <button
              type="button"
              disabled={hasStreamingMessage}
              onClick={() => void handleRegenerate(msg)}
              data-testid={`regenerate-btn-${arenaSideBadge ?? 'primary'}`}
              className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 disabled:opacity-40 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-100"
            >
              <RefreshCw className="h-3 w-3" />
              <span>{t('chats:messages.regenerate')}</span>
            </button>
          </div>

          {arenaSideBadge && (
            <button
              type="button"
              onClick={() => void handleSelectBranchNode(msg.id)}
              data-testid={`arena-pick-${arenaSideBadge}`}
              className={`inline-flex items-center gap-1 rounded-lg px-2.5 py-1 text-[11px] font-medium transition-colors ${
                isSelectedArenaBranch
                  ? 'bg-emerald-600 text-white'
                  : 'border border-emerald-500/40 bg-emerald-500/10 text-emerald-700 hover:bg-emerald-500/20 dark:text-emerald-300'
              }`}
            >
              <Check className="h-3 w-3" />
              {isSelectedArenaBranch
                ? t('chats:messages.arenaWinnerSelected')
                : t('chats:messages.chooseArenaWinner')}
            </button>
          )}
        </div>
      </div>
    );
  };

  return (
    <div data-testid="chats-workspace" className="flex h-full overflow-hidden">
      <ChatSidebar
        folders={folders}
        conversations={conversations}
        selectedFolderId={selectedFolderId}
        activeConversationId={activeConversationId}
        searchQuery={searchQuery}
        searchHits={searchHits}
        onSelectFolder={setSelectedFolderId}
        onCreateFolder={(name) => void handleCreateFolder(name)}
        onDeleteFolder={(fid) => void handleDeleteFolder(fid)}
        onNewChat={() => void handleNewChat()}
        onSelectConversation={(cid, focusMsgId) => {
          setActiveConversationId(cid);
          if (focusMsgId) {
            void loadConversationDetail(cid, focusMsgId);
          }
        }}
        onPinConversation={(cid, pinned) =>
          void handleUpdateConversation(cid, { isPinned: pinned })
        }
        onRenameConversation={(cid, title) => void handleUpdateConversation(cid, { title })}
        onMoveConversationToFolder={(cid, folderId) =>
          void handleUpdateConversation(cid, { folderId })
        }
        onDeleteConversation={(cid) => void handleDeleteConversation(cid)}
        onSearchChange={setSearchQuery}
      />

      {/* Main Conversation Pane */}
      <div className="flex min-w-0 flex-1 flex-col bg-zinc-50 dark:bg-zinc-950">
        {/* Top Toolbar */}
        <header className="flex flex-wrap items-center justify-between gap-2.5 border-b border-zinc-200 bg-white px-4 py-2.5 dark:border-zinc-800 dark:bg-zinc-950/90">
          <div className="flex flex-wrap items-center gap-3">
            <h1 className="text-sm font-semibold tracking-tight text-zinc-900 dark:text-white">
              {t('nav:tabs.chats.label')}
            </h1>

            {/* Primary Model Selector (Model A in Split View) */}
            <div className="flex items-center gap-1.5">
              <label
                htmlFor="chat-primary-model-select"
                className="text-[11px] font-medium text-zinc-500 dark:text-zinc-400"
              >
                {activeConversation?.splitViewEnabled
                  ? t('chats:toolbar.modelALabel')
                  : t('chats:toolbar.primaryModelLabel')}
              </label>
              <select
                id="chat-primary-model-select"
                data-testid="chat-primary-model-select"
                value={defaultPrimaryModelId ?? ''}
                onChange={(e) => {
                  const val = e.target.value || null;
                  if (activeConversation) {
                    void handleUpdateConversation(activeConversation.id, { modelConfigId: val });
                  }
                }}
                className="rounded-lg border border-zinc-200 bg-zinc-50 px-2.5 py-1 text-xs font-medium text-zinc-800 focus:border-indigo-500 focus:outline-none dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
              >
                {modelConfigs.length === 0 ? (
                  <option value="">{t('chats:toolbar.noModelRunning')}</option>
                ) : (
                  modelConfigs.map((cfg) => (
                    <option key={cfg.id} value={cfg.id}>
                      {runningSlotIds.has(cfg.id) ? `● ${cfg.name}` : cfg.name}
                    </option>
                  ))
                )}
              </select>
            </div>

            {/* Secondary Model Selector (Model B — visible in Arena Split View) */}
            {activeConversation?.splitViewEnabled && (
              <div className="flex items-center gap-1.5">
                <label
                  htmlFor="chat-secondary-model-select"
                  className="text-[11px] font-medium text-emerald-600 dark:text-emerald-400"
                >
                  {t('chats:toolbar.modelBLabel')}
                </label>
                <select
                  id="chat-secondary-model-select"
                  data-testid="chat-secondary-model-select"
                  value={defaultSecondaryModelId ?? ''}
                  onChange={(e) => {
                    const val = e.target.value || null;
                    if (activeConversation) {
                      void handleUpdateConversation(activeConversation.id, {
                        secondaryModelConfigId: val,
                      });
                    }
                  }}
                  className="rounded-lg border border-emerald-500/40 bg-zinc-50 px-2.5 py-1 text-xs font-medium text-zinc-800 focus:border-emerald-500 focus:outline-none dark:bg-zinc-900 dark:text-zinc-100"
                >
                  {modelConfigs.length === 0 ? (
                    <option value="">{t('chats:toolbar.noModelRunning')}</option>
                  ) : (
                    modelConfigs.map((cfg) => (
                      <option key={cfg.id} value={cfg.id}>
                        {runningSlotIds.has(cfg.id) ? `● ${cfg.name}` : cfg.name}
                      </option>
                    ))
                  )}
                </select>
              </div>
            )}

            {modelConfigs.length === 0 && onNavigateTab && (
              <button
                type="button"
                onClick={() => onNavigateTab('models')}
                className="rounded-lg border border-indigo-500/30 bg-indigo-500/10 px-2.5 py-1 text-[11px] font-medium text-indigo-700 hover:bg-indigo-500/20 dark:text-indigo-300"
              >
                {t('chats:toolbar.openModelsHint')}
              </button>
            )}
          </div>

          {/* Right Toolbar Controls: Split View Arena, Sandbox/System, System Prompt, Export */}
          <div className="flex flex-wrap items-center gap-2">
            {/* Split View Arena Toggle */}
            <button
              type="button"
              onClick={async () => {
                const conv = await ensureConversation();
                await handleUpdateConversation(conv.id, {
                  splitViewEnabled: !conv.splitViewEnabled,
                  secondaryModelConfigId: conv.secondaryModelConfigId ?? defaultSecondaryModelId,
                });
              }}
              aria-pressed={Boolean(activeConversation?.splitViewEnabled)}
              data-testid="chat-split-view-toggle"
              className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 text-xs font-medium transition-colors ${
                activeConversation?.splitViewEnabled
                  ? 'border-emerald-500 bg-emerald-500/15 text-emerald-700 dark:text-emerald-300'
                  : 'border-zinc-200 bg-white text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800'
              }`}
            >
              <Columns2 className="h-3.5 w-3.5" />
              {activeConversation?.splitViewEnabled
                ? t('chats:toolbar.splitViewActive')
                : t('chats:toolbar.splitViewEnable')}
            </button>

            {/* Sandbox / System Execution Mode Toggle */}
            <div
              role="group"
              title={t('chats:toolbar.modeTooltip')}
              className="inline-flex items-center rounded-lg border border-zinc-200 bg-zinc-100 p-0.5 dark:border-zinc-800 dark:bg-zinc-900"
            >
              {(['sandbox', 'system'] as const).map((mode: ChatExecutionMode) => {
                const active = (activeConversation?.executionMode ?? 'sandbox') === mode;
                return (
                  <button
                    key={mode}
                    type="button"
                    aria-pressed={active}
                    data-testid={`chat-mode-${mode}`}
                    onClick={async () => {
                      const conv = await ensureConversation();
                      await handleUpdateConversation(conv.id, { executionMode: mode });
                    }}
                    className={`inline-flex items-center gap-1 rounded-md px-2 py-1 text-[11px] font-medium transition-colors ${
                      active
                        ? mode === 'sandbox'
                          ? 'bg-indigo-600 text-white'
                          : 'bg-amber-600 text-white'
                        : 'text-zinc-600 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-100'
                    }`}
                  >
                    {mode === 'sandbox' ? (
                      <Shield className="h-3 w-3" />
                    ) : (
                      <Terminal className="h-3 w-3" />
                    )}
                    {mode === 'sandbox'
                      ? t('chats:toolbar.modeSandbox')
                      : t('chats:toolbar.modeSystem')}
                  </button>
                );
              })}
            </div>

            {/* System Prompt Toggle */}
            <button
              type="button"
              onClick={() => setSystemPromptOpen((v) => !v)}
              data-testid="chat-system-prompt-toggle"
              className={`inline-flex items-center gap-1 rounded-lg border px-2.5 py-1 text-xs font-medium transition-colors ${
                systemPromptOpen
                  ? 'border-indigo-500 bg-indigo-500/10 text-indigo-700 dark:text-indigo-300'
                  : 'border-zinc-200 bg-white text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800'
              }`}
            >
              <SlidersHorizontal className="h-3.5 w-3.5" />
              {t('chats:toolbar.systemPromptButton')}
            </button>

            {/* Export Dropdown (Markdown / JSON) */}
            <div ref={exportMenuRef} className="relative">
              <button
                type="button"
                disabled={!activeConversation}
                onClick={() => setExportMenuOpen((v) => !v)}
                data-testid="chat-export-btn"
                className="inline-flex items-center gap-1 rounded-lg border border-zinc-200 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-40 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800"
              >
                <Download className="h-3.5 w-3.5" />
                {t('chats:toolbar.exportButton')}
              </button>
              {exportMenuOpen && (
                <div
                  data-testid="chat-export-menu"
                  className="absolute right-0 top-9 z-30 w-52 rounded-xl border border-zinc-200 bg-white p-1.5 shadow-xl dark:border-zinc-700 dark:bg-zinc-900"
                >
                  <button
                    type="button"
                    onClick={() => void handleExport('markdown')}
                    data-testid="chat-export-md"
                    className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800"
                  >
                    <FileText className="h-3.5 w-3.5 text-indigo-500" />
                    {t('chats:toolbar.exportMarkdown')}
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleExport('json')}
                    data-testid="chat-export-json"
                    className="flex w-full items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800"
                  >
                    <FileCode2 className="h-3.5 w-3.5 text-emerald-500" />
                    {t('chats:toolbar.exportJson')}
                  </button>
                </div>
              )}
            </div>
          </div>
        </header>

        {/* System Prompt Collapsible Bar */}
        {systemPromptOpen && activeConversation && (
          <div className="flex flex-wrap items-center gap-2 border-b border-zinc-200 bg-zinc-100/70 px-4 py-2.5 dark:border-zinc-800 dark:bg-zinc-900/60">
            <textarea
              rows={2}
              value={systemPromptDraft}
              onChange={(e) => setSystemPromptDraft(e.target.value)}
              placeholder={t('chats:toolbar.systemPromptPlaceholder')}
              data-testid="chat-system-prompt-input"
              className="min-w-0 flex-1 rounded-xl border border-zinc-300 bg-white px-3 py-1.5 text-xs text-zinc-900 focus:border-indigo-500 focus:outline-none dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
            <button
              type="button"
              onClick={() => {
                void handleUpdateConversation(activeConversation.id, {
                  systemPrompt: systemPromptDraft.trim() || null,
                });
                setSystemPromptOpen(false);
              }}
              className="rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500"
            >
              {t('chats:toolbar.saveSystemPrompt')}
            </button>
          </div>
        )}

        {/* Export Notice & Error Banner */}
        {exportNotice && (
          <div
            role="status"
            data-testid="chat-export-notice"
            className="border-b border-emerald-500/30 bg-emerald-500/10 px-4 py-2 text-xs font-medium text-emerald-700 dark:text-emerald-300"
          >
            {exportNotice}
          </div>
        )}
        {error && (
          <div
            role="alert"
            className="border-b border-rose-500/30 bg-rose-500/10 px-4 py-2 text-xs text-rose-700 dark:text-rose-300"
          >
            {error}
          </div>
        )}

        {/* Message Thread */}
        <div data-testid="chat-message-list" className="flex-1 overflow-y-auto px-4 py-6 md:px-8">
          {turns.length === 0 ? (
            <div className="mx-auto flex h-full max-w-xl flex-col items-center justify-center text-center">
              <div className="mb-4 flex h-12 w-12 items-center justify-center rounded-2xl bg-indigo-500/15 text-indigo-600 dark:text-indigo-400">
                <Sparkles className="h-6 w-6" />
              </div>
              <h2 className="text-lg font-semibold text-zinc-900 dark:text-white">
                {t('chats:messages.emptyTitle')}
              </h2>
              <p className="mt-1.5 text-sm text-zinc-500 dark:text-zinc-400">
                {t('chats:messages.emptySubtitle')}
              </p>
            </div>
          ) : (
            <div className="mx-auto max-w-5xl space-y-6">
              {turns.map((turn) => {
                const isEditing = editingMessageId === turn.userMessage.id;
                const isArenaTurn = turn.secondaryAssistant !== null;

                return (
                  <div key={turn.userMessage.id} className="space-y-4">
                    {/* User Prompt Bubble */}
                    <div
                      data-testid={`user-message-${turn.userMessage.id}`}
                      className="ml-auto max-w-3xl rounded-2xl border border-indigo-500/30 bg-indigo-500/10 p-4 dark:bg-indigo-500/15"
                    >
                      <div className="mb-1.5 flex items-center justify-between gap-2 text-xs">
                        <span className="inline-flex items-center gap-1.5 font-semibold text-indigo-700 dark:text-indigo-300">
                          <User className="h-3.5 w-3.5" />
                          {t('chats:messages.youLabel')}
                        </span>

                        <div className="flex items-center gap-1.5">
                          {/* Non-destructive Branch Switcher (< 1 / N >) */}
                          {turn.userSiblings.length > 1 && (
                            <div
                              data-testid="branch-switcher-user"
                              className="inline-flex items-center gap-1 rounded-lg border border-indigo-500/30 bg-white/80 px-1.5 py-0.5 font-mono text-[11px] text-indigo-700 dark:bg-zinc-900/90 dark:text-indigo-300"
                            >
                              <button
                                type="button"
                                disabled={turn.userSiblingIndex <= 0}
                                onClick={() => {
                                  const prev = turn.userSiblings[turn.userSiblingIndex - 1];
                                  if (prev) void handleSelectBranchNode(prev.id);
                                }}
                                aria-label={t('chats:messages.prevBranch')}
                                data-testid="branch-prev-btn"
                                className="rounded p-0.5 hover:bg-indigo-500/15 disabled:opacity-30"
                              >
                                <ChevronLeft className="h-3 w-3" />
                              </button>
                              <span data-testid="branch-counter">
                                {t('chats:messages.branchIndicator', {
                                  current: turn.userSiblingIndex + 1,
                                  total: turn.userSiblings.length,
                                })}
                              </span>
                              <button
                                type="button"
                                disabled={turn.userSiblingIndex >= turn.userSiblings.length - 1}
                                onClick={() => {
                                  const next = turn.userSiblings[turn.userSiblingIndex + 1];
                                  if (next) void handleSelectBranchNode(next.id);
                                }}
                                aria-label={t('chats:messages.nextBranch')}
                                data-testid="branch-next-btn"
                                className="rounded p-0.5 hover:bg-indigo-500/15 disabled:opacity-30"
                              >
                                <ChevronRight className="h-3 w-3" />
                              </button>
                            </div>
                          )}

                          {!isEditing && (
                            <button
                              type="button"
                              onClick={() => {
                                setEditingMessageId(turn.userMessage.id);
                                setEditingText(turn.userMessage.content);
                              }}
                              title={t('chats:messages.editMessage')}
                              data-testid="edit-message-btn"
                              className="inline-flex items-center gap-1 rounded-lg px-2 py-0.5 text-[11px] text-indigo-700 hover:bg-indigo-500/15 dark:text-indigo-300"
                            >
                              <Pencil className="h-3 w-3" />
                              {t('chats:messages.editMessage')}
                            </button>
                          )}
                        </div>
                      </div>

                      {/* Message Attachments */}
                      {turn.userMessage.attachments.length > 0 && (
                        <div
                          data-testid="message-attachments"
                          className="mb-2.5 flex flex-wrap gap-2"
                        >
                          {turn.userMessage.attachments.map((att) => (
                            <div
                              key={att.id}
                              data-testid={`message-attachment-${att.name}`}
                              className="inline-flex items-center gap-2 rounded-xl border border-indigo-500/30 bg-white/80 px-2.5 py-1.5 text-xs dark:bg-zinc-900/90"
                            >
                              {att.kind === 'image' && att.dataUrl ? (
                                <img
                                  src={att.dataUrl}
                                  alt={att.name}
                                  className="h-10 w-10 rounded-lg object-cover"
                                />
                              ) : att.kind === 'code' ? (
                                <FileCode2 className="h-4 w-4 text-sky-500" />
                              ) : (
                                <FileText className="h-4 w-4 text-indigo-500" />
                              )}
                              <div className="min-w-0">
                                <div className="max-w-44 truncate font-medium text-zinc-900 dark:text-zinc-100">
                                  {att.name}
                                </div>
                                <div className="text-[10px] text-zinc-500 dark:text-zinc-400">
                                  {att.kind === 'image'
                                    ? t('chats:composer.attachmentKinds.image')
                                    : att.kind === 'code'
                                      ? t('chats:composer.attachmentKinds.code')
                                      : att.kind === 'pdf'
                                        ? t('chats:composer.attachmentKinds.pdf')
                                        : t('chats:composer.attachmentKinds.text')}
                                  {att.lineCount !== null
                                    ? ` · ${t('chats:composer.attachmentLines', { count: att.lineCount })}`
                                    : ''}
                                </div>
                              </div>
                            </div>
                          ))}
                        </div>
                      )}

                      {isEditing ? (
                        <div className="space-y-2">
                          <textarea
                            rows={3}
                            value={editingText}
                            onChange={(e) => setEditingText(e.target.value)}
                            data-testid="edit-message-textarea"
                            className="w-full rounded-xl border border-indigo-500 bg-white p-2.5 text-sm text-zinc-900 focus:outline-none dark:bg-zinc-950 dark:text-white"
                          />
                          <div className="flex justify-end gap-2">
                            <button
                              type="button"
                              onClick={() => setEditingMessageId(null)}
                              className="rounded-lg px-3 py-1 text-xs text-zinc-600 hover:bg-zinc-200/70 dark:text-zinc-300 dark:hover:bg-zinc-800"
                            >
                              {t('chats:messages.cancelEdit')}
                            </button>
                            <button
                              type="button"
                              onClick={() => void handleSaveEditBranch(turn.userMessage)}
                              data-testid="save-edit-branch-btn"
                              className="rounded-lg bg-indigo-600 px-3 py-1 text-xs font-semibold text-white hover:bg-indigo-500"
                            >
                              {t('chats:messages.saveEditBranch')}
                            </button>
                          </div>
                        </div>
                      ) : (
                        <p className="whitespace-pre-wrap break-words text-sm text-zinc-900 dark:text-zinc-100">
                          {turn.userMessage.content}
                        </p>
                      )}
                    </div>

                    {/* Assistant Response(s): Single Column OR Two-Model Split View Arena */}
                    {isArenaTurn ? (
                      <div data-testid="arena-split-row" className="grid gap-4 lg:grid-cols-2">
                        {turn.primaryAssistant &&
                          renderAssistantCard(
                            turn.primaryAssistant,
                            turn.primarySiblings,
                            turn.primarySiblingIndex,
                            'primary',
                          )}
                        {turn.secondaryAssistant &&
                          renderAssistantCard(
                            turn.secondaryAssistant,
                            turn.secondarySiblings,
                            turn.secondarySiblingIndex,
                            'secondary',
                          )}
                      </div>
                    ) : (
                      turn.primaryAssistant &&
                      renderAssistantCard(
                        turn.primaryAssistant,
                        turn.primarySiblings,
                        turn.primarySiblingIndex,
                      )
                    )}
                  </div>
                );
              })}
              <div ref={threadEndRef} />
            </div>
          )}
        </div>

        {/* Composer */}
        <footer
          data-testid="chat-composer"
          className="border-t border-zinc-200 bg-white px-4 py-3 dark:border-zinc-800 dark:bg-zinc-950/90 md:px-8"
        >
          <div className="mx-auto max-w-5xl space-y-2.5">
            {/* Pending Attachments Preview Strip */}
            {attachments.length > 0 && (
              <div data-testid="composer-attachments" className="flex flex-wrap gap-2">
                {attachments.map((att) => (
                  <div
                    key={att.id}
                    data-testid={`pending-attachment-${att.name}`}
                    className="inline-flex items-center gap-2 rounded-xl border border-zinc-200 bg-zinc-50 px-2.5 py-1.5 text-xs dark:border-zinc-700 dark:bg-zinc-900"
                  >
                    {att.kind === 'image' && att.dataUrl ? (
                      <img
                        src={att.dataUrl}
                        alt={att.name}
                        className="h-8 w-8 rounded-md object-cover"
                      />
                    ) : att.kind === 'image' ? (
                      <ImageIcon className="h-4 w-4 text-emerald-500" />
                    ) : att.kind === 'code' ? (
                      <FileCode2 className="h-4 w-4 text-sky-500" />
                    ) : (
                      <FileText className="h-4 w-4 text-indigo-500" />
                    )}
                    <span className="max-w-44 truncate font-medium text-zinc-800 dark:text-zinc-200">
                      {att.name}
                    </span>
                    <button
                      type="button"
                      onClick={() =>
                        setAttachments((prev) => prev.filter((item) => item.id !== att.id))
                      }
                      aria-label={t('chats:composer.removeAttachment')}
                      className="rounded p-0.5 text-zinc-400 hover:bg-zinc-200 hover:text-zinc-800 dark:hover:bg-zinc-800 dark:hover:text-white"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )}

            <div className="flex items-end gap-2 rounded-2xl border border-zinc-300 bg-zinc-50 p-2 focus-within:border-indigo-500 dark:border-zinc-700 dark:bg-zinc-900">
              <input
                ref={fileInputRef}
                type="file"
                multiple
                accept=".png,.jpg,.jpeg,.webp,.gif,.pdf,.txt,.md,.json,.csv,.ts,.tsx,.js,.jsx,.rs,.py,.go,.java,.c,.cpp,.h,.html,.css,.sql,.yaml,.yml,.toml,.sh,.ps1"
                onChange={(e) => void handleWebFileInputChange(e.target.files)}
                data-testid="chat-file-input"
                className="hidden"
              />
              <button
                type="button"
                onClick={() => void handleNativeAttach()}
                title={t('chats:composer.attachButton')}
                aria-label={t('chats:composer.attachButton')}
                data-testid="chat-attach-btn"
                className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl text-zinc-500 transition-colors hover:bg-zinc-200 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-white"
              >
                <Paperclip className="h-4 w-4" />
              </button>

              <textarea
                rows={2}
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault();
                    if (!hasStreamingMessage) {
                      void handleSendMessage();
                    }
                  }
                }}
                placeholder={t('chats:composer.placeholder')}
                data-testid="chat-input"
                className="max-h-40 min-h-[40px] flex-1 resize-none bg-transparent py-1.5 text-sm text-zinc-900 placeholder:text-zinc-400 focus:outline-none dark:text-zinc-100"
              />

              {hasStreamingMessage ? (
                <button
                  type="button"
                  onClick={() => void handleStopStreaming()}
                  data-testid="chat-stop-btn"
                  className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-xl bg-rose-600 px-3.5 text-xs font-semibold text-white transition-colors hover:bg-rose-500"
                >
                  <Square className="h-3.5 w-3.5 fill-current" />
                  {t('chats:composer.stopButton')}
                </button>
              ) : (
                <button
                  type="button"
                  disabled={!draft.trim() && attachments.length === 0}
                  onClick={() => void handleSendMessage()}
                  data-testid="chat-send-btn"
                  className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-xl bg-indigo-600 px-3.5 text-xs font-semibold text-white transition-colors hover:bg-indigo-500 disabled:opacity-40"
                >
                  <Send className="h-3.5 w-3.5" />
                  {t('chats:composer.sendButton')}
                </button>
              )}
            </div>

            <div className="text-[11px] text-zinc-500 dark:text-zinc-400">
              {t('chats:composer.branchingHint')}
            </div>
          </div>
        </footer>
      </div>
    </div>
  );
}

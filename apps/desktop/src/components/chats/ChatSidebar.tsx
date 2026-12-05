import { useEffect, useRef, useState } from 'react';
import {
  Folder,
  FolderPlus,
  MessageSquare,
  MoreVertical,
  Pencil,
  Pin,
  PinOff,
  Plus,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ChatConversation, ChatFolder, ChatSearchHit } from '@myagent/shared';

interface ChatSidebarProps {
  folders: ChatFolder[];
  conversations: ChatConversation[];
  selectedFolderId: string | null;
  activeConversationId: string | null;
  searchQuery: string;
  searchHits: ChatSearchHit[];
  onSelectFolder: (folderId: string | null) => void;
  onCreateFolder: (name: string) => void;
  onDeleteFolder: (folderId: string) => void;
  onNewChat: () => void;
  onSelectConversation: (conversationId: string, focusMessageId?: string) => void;
  onPinConversation: (conversationId: string, pinned: boolean) => void;
  onRenameConversation: (conversationId: string, newTitle: string) => void;
  onMoveConversationToFolder: (conversationId: string, folderId: string | null) => void;
  onDeleteConversation: (conversationId: string) => void;
  onSearchChange: (q: string) => void;
}

export function ChatSidebar({
  folders,
  conversations,
  selectedFolderId,
  activeConversationId,
  searchQuery,
  searchHits,
  onSelectFolder,
  onCreateFolder,
  onDeleteFolder,
  onNewChat,
  onSelectConversation,
  onPinConversation,
  onRenameConversation,
  onMoveConversationToFolder,
  onDeleteConversation,
  onSearchChange,
}: ChatSidebarProps) {
  const { t } = useTranslation('chats');
  const [creatingFolder, setCreatingFolder] = useState(false);
  const [newFolderName, setNewFolderName] = useState('');
  const [openMenuId, setOpenMenuId] = useState<string | null>(null);
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameText, setRenameText] = useState('');
  const menuContainerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const onPointerDown = (e: MouseEvent) => {
      if (menuContainerRef.current && !menuContainerRef.current.contains(e.target as Node)) {
        setOpenMenuId(null);
      }
    };
    window.addEventListener('mousedown', onPointerDown);
    return () => window.removeEventListener('mousedown', onPointerDown);
  }, []);

  const visibleConversations = selectedFolderId
    ? conversations.filter((c) => c.folderId === selectedFolderId)
    : conversations;

  const pinned = visibleConversations.filter((c) => c.isPinned);
  const recent = visibleConversations.filter((c) => !c.isPinned);

  const handleCreateFolderSubmit = () => {
    const trimmed = newFolderName.trim();
    if (!trimmed) return;
    onCreateFolder(trimmed);
    setNewFolderName('');
    setCreatingFolder(false);
  };

  const handleRenameSubmit = (convId: string) => {
    const trimmed = renameText.trim();
    if (trimmed) {
      onRenameConversation(convId, trimmed);
    }
    setRenamingId(null);
  };

  const renderConversationRow = (conv: ChatConversation) => {
    const isActive = conv.id === activeConversationId;
    const menuOpen = openMenuId === conv.id;
    const isRenaming = renamingId === conv.id;

    return (
      <div
        key={conv.id}
        data-testid={`chat-conv-item-${conv.id}`}
        className={`group relative flex items-center gap-1.5 rounded-xl border px-2.5 py-2 transition-colors ${
          isActive
            ? 'border-indigo-500/40 bg-indigo-500/10 text-zinc-900 dark:bg-indigo-500/15 dark:text-white'
            : 'border-transparent text-zinc-700 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800/70'
        }`}
      >
        {isRenaming ? (
          <input
            type="text"
            value={renameText}
            onChange={(e) => setRenameText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') handleRenameSubmit(conv.id);
              if (e.key === 'Escape') setRenamingId(null);
            }}
            onBlur={() => handleRenameSubmit(conv.id)}
            autoFocus
            className="w-full rounded-md border border-indigo-500 bg-white px-2 py-0.5 text-xs text-zinc-900 focus:outline-none dark:bg-zinc-900 dark:text-white"
          />
        ) : (
          <button
            type="button"
            onClick={() => onSelectConversation(conv.id)}
            className="min-w-0 flex-1 text-left"
          >
            <div className="flex items-center gap-1.5">
              {conv.isPinned && <Pin className="h-3 w-3 shrink-0 text-amber-500" />}
              <span className="truncate text-xs font-medium">{conv.title}</span>
            </div>
            <div className="mt-0.5 flex items-center gap-2 text-[10px] text-zinc-500 dark:text-zinc-400">
              <span>{t('sidebar.messagesCount', { count: conv.messageCount })}</span>
              {conv.lastMessagePreview && (
                <span className="truncate opacity-80">{conv.lastMessagePreview}</span>
              )}
            </div>
          </button>
        )}

        {!isRenaming && (
          <div className="relative shrink-0" ref={menuOpen ? menuContainerRef : undefined}>
            <button
              type="button"
              onClick={() => setOpenMenuId(menuOpen ? null : conv.id)}
              aria-label={t('sidebar.renameChat')}
              data-testid={`chat-conv-menu-${conv.id}`}
              className="rounded-md p-1 text-zinc-400 opacity-70 hover:bg-zinc-200 hover:text-zinc-800 group-hover:opacity-100 dark:hover:bg-zinc-700 dark:hover:text-white"
            >
              <MoreVertical className="h-3.5 w-3.5" />
            </button>

            {menuOpen && (
              <div
                data-testid={`chat-conv-dropdown-${conv.id}`}
                className="absolute right-0 top-7 z-30 w-48 rounded-xl border border-zinc-200 bg-white p-1.5 shadow-xl dark:border-zinc-700 dark:bg-zinc-900"
              >
                <button
                  type="button"
                  onClick={() => {
                    onPinConversation(conv.id, !conv.isPinned);
                    setOpenMenuId(null);
                  }}
                  data-testid={`chat-pin-btn-${conv.id}`}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800"
                >
                  {conv.isPinned ? (
                    <PinOff className="h-3.5 w-3.5" />
                  ) : (
                    <Pin className="h-3.5 w-3.5" />
                  )}
                  {conv.isPinned ? t('sidebar.unpinChat') : t('sidebar.pinChat')}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setRenamingId(conv.id);
                    setRenameText(conv.title);
                    setOpenMenuId(null);
                  }}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800"
                >
                  <Pencil className="h-3.5 w-3.5" />
                  {t('sidebar.renameChat')}
                </button>

                {folders.length > 0 && (
                  <div className="my-1 border-t border-zinc-200 pt-1 dark:border-zinc-800">
                    <div className="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-zinc-400">
                      {t('sidebar.moveToFolder')}
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        onMoveConversationToFolder(conv.id, null);
                        setOpenMenuId(null);
                      }}
                      className={`flex w-full items-center gap-2 rounded-lg px-2.5 py-1 text-xs ${
                        conv.folderId === null
                          ? 'bg-indigo-500/10 font-medium text-indigo-600 dark:text-indigo-300'
                          : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'
                      }`}
                    >
                      {t('sidebar.noFolderOption')}
                    </button>
                    {folders.map((f) => (
                      <button
                        key={f.id}
                        type="button"
                        onClick={() => {
                          onMoveConversationToFolder(conv.id, f.id);
                          setOpenMenuId(null);
                        }}
                        data-testid={`chat-move-folder-${f.name}`}
                        className={`flex w-full items-center gap-2 rounded-lg px-2.5 py-1 text-xs ${
                          conv.folderId === f.id
                            ? 'bg-indigo-500/10 font-medium text-indigo-600 dark:text-indigo-300'
                            : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'
                        }`}
                      >
                        <Folder className="h-3 w-3 shrink-0" />
                        <span className="truncate">{f.name}</span>
                      </button>
                    ))}
                  </div>
                )}

                <div className="my-1 border-t border-zinc-200 dark:border-zinc-800" />
                <button
                  type="button"
                  onClick={() => {
                    onDeleteConversation(conv.id);
                    setOpenMenuId(null);
                  }}
                  data-testid={`chat-delete-btn-${conv.id}`}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs font-medium text-rose-600 hover:bg-rose-50 dark:text-rose-400 dark:hover:bg-rose-950/40"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  {t('sidebar.deleteChat')}
                </button>
              </div>
            )}
          </div>
        )}
      </div>
    );
  };

  return (
    <aside
      data-testid="chat-sidebar"
      className="flex h-full w-72 shrink-0 flex-col border-r border-zinc-200 bg-zinc-50/70 dark:border-zinc-800 dark:bg-zinc-950/80"
    >
      {/* Top: New Chat + FTS5 Search */}
      <div className="space-y-2.5 border-b border-zinc-200 p-3 dark:border-zinc-800">
        <button
          type="button"
          onClick={onNewChat}
          data-testid="new-chat-btn"
          className="flex w-full items-center justify-center gap-2 rounded-xl bg-indigo-600 px-3 py-2 text-xs font-semibold text-white shadow-xs transition-colors hover:bg-indigo-500"
        >
          <Plus className="h-4 w-4" />
          {t('newChat')}
        </button>

        <div className="relative">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-zinc-400" />
          <input
            type="search"
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
            placeholder={t('sidebar.searchPlaceholder')}
            data-testid="chat-search-input"
            className="w-full rounded-xl border border-zinc-200 bg-white py-1.5 pl-8 pr-7 text-xs text-zinc-900 placeholder:text-zinc-400 focus:border-indigo-500 focus:outline-none dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-100"
          />
          {searchQuery && (
            <button
              type="button"
              onClick={() => onSearchChange('')}
              aria-label={t('sidebar.clearSearch')}
              className="absolute right-2 top-1/2 -translate-y-1/2 rounded p-0.5 text-zinc-400 hover:text-zinc-700 dark:hover:text-zinc-200"
            >
              <X className="h-3 w-3" />
            </button>
          )}
        </div>
      </div>

      {/* Folders Section */}
      <div className="space-y-1.5 border-b border-zinc-200 p-3 dark:border-zinc-800">
        <div className="flex items-center justify-between">
          <span className="text-[10px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
            {t('sidebar.foldersTitle')}
          </span>
          <button
            type="button"
            onClick={() => setCreatingFolder((v) => !v)}
            title={t('sidebar.newFolderButton')}
            aria-label={t('sidebar.newFolderButton')}
            data-testid="new-folder-btn"
            className="rounded-md p-1 text-zinc-500 hover:bg-zinc-200 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-white"
          >
            <FolderPlus className="h-3.5 w-3.5" />
          </button>
        </div>

        {creatingFolder && (
          <div className="flex items-center gap-1">
            <input
              type="text"
              value={newFolderName}
              onChange={(e) => setNewFolderName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') handleCreateFolderSubmit();
                if (e.key === 'Escape') setCreatingFolder(false);
              }}
              placeholder={t('sidebar.newFolderPlaceholder')}
              data-testid="new-folder-input"
              autoFocus
              className="min-w-0 flex-1 rounded-lg border border-zinc-300 bg-white px-2 py-1 text-xs text-zinc-900 focus:border-indigo-500 focus:outline-none dark:border-zinc-700 dark:bg-zinc-900 dark:text-white"
            />
            <button
              type="button"
              onClick={handleCreateFolderSubmit}
              data-testid="create-folder-confirm-btn"
              className="rounded-lg bg-indigo-600 px-2 py-1 text-[11px] font-medium text-white hover:bg-indigo-500"
            >
              {t('sidebar.createFolderConfirm')}
            </button>
          </div>
        )}

        <div className="flex flex-wrap gap-1">
          <button
            type="button"
            onClick={() => onSelectFolder(null)}
            data-testid="chat-folder-all"
            className={`inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors ${
              selectedFolderId === null
                ? 'bg-indigo-600 text-white'
                : 'bg-zinc-200/70 text-zinc-700 hover:bg-zinc-200 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800'
            }`}
          >
            <MessageSquare className="h-3 w-3" />
            {t('sidebar.allChats')}
          </button>

          {folders.map((folder) => {
            const active = selectedFolderId === folder.id;
            return (
              <div
                key={folder.id}
                className={`inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors ${
                  active
                    ? 'bg-indigo-600 text-white'
                    : 'bg-zinc-200/70 text-zinc-700 hover:bg-zinc-200 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800'
                }`}
              >
                <button
                  type="button"
                  onClick={() => onSelectFolder(folder.id)}
                  data-testid={`chat-folder-${folder.name}`}
                  className="inline-flex items-center gap-1"
                >
                  <Folder className="h-3 w-3" />
                  <span className="max-w-28 truncate">{folder.name}</span>
                </button>
                <button
                  type="button"
                  onClick={() => onDeleteFolder(folder.id)}
                  aria-label={t('sidebar.deleteFolder')}
                  className="rounded p-0.5 opacity-60 hover:opacity-100"
                >
                  <X className="h-2.5 w-2.5" />
                </button>
              </div>
            );
          })}
        </div>
      </div>

      {/* Body: Either FTS5 Search Results OR Pinned + Recent Conversations */}
      <div className="flex-1 space-y-3 overflow-y-auto p-2.5">
        {searchQuery.trim() ? (
          <div data-testid="chat-search-results" className="space-y-1.5">
            <div className="px-2 text-[10px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
              {t('sidebar.searchResultsTitle', { count: searchHits.length })}
            </div>
            {searchHits.length === 0 ? (
              <p className="px-2 py-4 text-center text-xs text-zinc-500 dark:text-zinc-400">
                {t('sidebar.noSearchResults')}
              </p>
            ) : (
              searchHits.map((hit) => (
                <button
                  key={`${hit.conversationId}:${hit.messageId}`}
                  type="button"
                  onClick={() => onSelectConversation(hit.conversationId, hit.messageId)}
                  data-testid={`chat-search-hit-${hit.messageId}`}
                  className="w-full rounded-xl border border-zinc-200 bg-white p-2.5 text-left transition-colors hover:border-indigo-500/40 dark:border-zinc-800 dark:bg-zinc-900/70"
                >
                  <div className="truncate text-xs font-semibold text-zinc-900 dark:text-white">
                    {hit.conversationTitle}
                  </div>
                  <p className="mt-1 line-clamp-2 text-[11px] text-zinc-600 dark:text-zinc-300">
                    {hit.snippet}
                  </p>
                </button>
              ))
            )}
          </div>
        ) : visibleConversations.length === 0 ? (
          <p className="px-3 py-8 text-center text-xs text-zinc-500 dark:text-zinc-400">
            {t('sidebar.emptyConversations')}
          </p>
        ) : (
          <>
            {pinned.length > 0 && (
              <div className="space-y-1" data-testid="chat-pinned-section">
                <div className="px-2 text-[10px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                  {t('sidebar.pinnedSection')}
                </div>
                {pinned.map(renderConversationRow)}
              </div>
            )}
            <div className="space-y-1">
              <div className="px-2 text-[10px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                {t('sidebar.recentSection')}
              </div>
              {recent.map(renderConversationRow)}
            </div>
          </>
        )}
      </div>
    </aside>
  );
}

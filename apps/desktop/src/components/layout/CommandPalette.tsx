import { Search, type LucideIcon } from 'lucide-react';
import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

export interface CommandPaletteItem {
  id: string;
  label: string;
  group: 'navigation' | 'actions';
  keywords?: string;
  icon: LucideIcon;
  disabled?: boolean;
  onSelect: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  items: CommandPaletteItem[];
  onClose: () => void;
}

export function filterCommandItems(
  items: readonly CommandPaletteItem[],
  query: string,
): CommandPaletteItem[] {
  const normalized = query.trim().toLowerCase();
  if (!normalized) {
    return [...items];
  }
  return items.filter((item) => {
    const haystack = `${item.label} ${item.keywords ?? ''}`.toLowerCase();
    return haystack.includes(normalized);
  });
}

export function CommandPalette({ open, items, onClose }: CommandPaletteProps) {
  const { t } = useTranslation('common');
  const listboxId = useId();
  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const optionRefs = useRef<Map<string, HTMLButtonElement>>(new Map());
  const previouslyFocusedRef = useRef<HTMLElement | null>(null);

  const filtered = useMemo(() => filterCommandItems(items, query), [items, query]);
  const safeActiveIndex = filtered.length > 0 ? Math.min(activeIndex, filtered.length - 1) : 0;
  const activeItem = filtered[safeActiveIndex];
  const optionDomId = (itemId: string) => `${listboxId}-opt-${itemId}`;
  const activeOptionId = activeItem ? optionDomId(activeItem.id) : undefined;

  // Open/close native modal <dialog> so background is truly inert and focus is trapped.
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) {
      return;
    }

    if (open) {
      previouslyFocusedRef.current =
        document.activeElement instanceof HTMLElement ? document.activeElement : null;
      setQuery('');
      setActiveIndex(0);
      if (!dialog.open) {
        dialog.showModal();
      }
      requestAnimationFrame(() => inputRef.current?.focus());
    } else {
      if (dialog.open) {
        dialog.close();
      }
      if (previouslyFocusedRef.current) {
        previouslyFocusedRef.current.focus();
        previouslyFocusedRef.current = null;
      }
    }
  }, [open]);

  // Keep the active option scrolled into view during keyboard navigation.
  useEffect(() => {
    if (!open || !activeItem) {
      return;
    }
    const el = optionRefs.current.get(activeItem.id);
    if (el && typeof el.scrollIntoView === 'function') {
      el.scrollIntoView({ block: 'nearest' });
    }
  }, [open, activeItem]);

  const executeItem = (item: CommandPaletteItem | undefined) => {
    if (!item || item.disabled) {
      return;
    }
    onClose();
    item.onSelect();
  };

  const handleKeyDown = (event: React.KeyboardEvent<HTMLDialogElement>) => {
    if (event.key === 'Tab') {
      // Keep focus contained on the combobox input while the modal is open.
      event.preventDefault();
      inputRef.current?.focus();
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      onClose();
      return;
    }
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      if (filtered.length > 0) {
        setActiveIndex((idx) => (idx + 1) % filtered.length);
      }
      return;
    }
    if (event.key === 'ArrowUp') {
      event.preventDefault();
      if (filtered.length > 0) {
        setActiveIndex((idx) => (idx - 1 + filtered.length) % filtered.length);
      }
      return;
    }
    if (event.key === 'Enter') {
      event.preventDefault();
      executeItem(filtered[safeActiveIndex]);
    }
  };

  const navItems = filtered.filter((i) => i.group === 'navigation');
  const actionItems = filtered.filter((i) => i.group === 'actions');

  const renderGroup = (groupKey: 'navigation' | 'actions', groupItems: CommandPaletteItem[]) => {
    if (groupItems.length === 0) {
      return null;
    }
    return (
      <div role="group" aria-label={t(`commandPalette.groups.${groupKey}`)} className="py-1.5">
        <div
          aria-hidden="true"
          className="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400"
        >
          {t(`commandPalette.groups.${groupKey}`)}
        </div>
        {groupItems.map((item) => {
          const globalIndex = filtered.indexOf(item);
          const isSelected = globalIndex === safeActiveIndex;
          const Icon = item.icon;
          return (
            <button
              key={item.id}
              id={optionDomId(item.id)}
              ref={(node) => {
                if (node) {
                  optionRefs.current.set(item.id, node);
                } else {
                  optionRefs.current.delete(item.id);
                }
              }}
              type="button"
              role="option"
              tabIndex={-1}
              aria-selected={isSelected}
              aria-disabled={item.disabled}
              onFocus={() => setActiveIndex(globalIndex)}
              onMouseEnter={() => setActiveIndex(globalIndex)}
              onClick={() => executeItem(item)}
              className={`flex w-full items-center gap-2.5 px-3 py-2 text-left text-sm transition-colors ${
                item.disabled
                  ? 'cursor-not-allowed text-zinc-400 opacity-50 dark:text-zinc-600'
                  : isSelected
                    ? 'bg-indigo-600/15 text-indigo-700 dark:bg-indigo-500/20 dark:text-indigo-200'
                    : 'text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800/80'
              }`}
            >
              <Icon className="h-4 w-4 shrink-0" />
              <span className="truncate">{item.label}</span>
            </button>
          );
        })}
      </div>
    );
  };

  return (
    <dialog
      ref={dialogRef}
      aria-label={t('commandPalette.dialogLabel')}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClick={(event) => {
        if (event.target === dialogRef.current) {
          onClose();
        }
      }}
      onKeyDown={handleKeyDown}
      className="mx-auto mt-20 w-full max-w-lg overflow-hidden rounded-2xl border border-zinc-200 bg-white p-0 text-zinc-900 shadow-2xl backdrop:bg-black/50 backdrop:backdrop-blur-xs dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-100"
    >
      <div className="flex items-center gap-2.5 border-b border-zinc-200 px-3.5 py-3 dark:border-zinc-800">
        <Search className="h-4 w-4 text-zinc-400" />
        <input
          ref={inputRef}
          type="text"
          role="combobox"
          aria-expanded={open}
          aria-autocomplete="list"
          aria-controls={listboxId}
          aria-activedescendant={activeOptionId}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setActiveIndex(0);
          }}
          placeholder={t('commandPalette.searchPlaceholder')}
          className="w-full bg-transparent text-sm text-zinc-900 placeholder:text-zinc-400 focus:outline-none dark:text-zinc-100 dark:placeholder:text-zinc-500"
        />
        <kbd className="rounded border border-zinc-300 bg-zinc-100 px-1.5 py-0.5 font-mono text-[10px] text-zinc-500 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-400">
          {t('commandPalette.shortcut')}
        </kbd>
      </div>

      <div id={listboxId} role="listbox" className="max-h-80 overflow-y-auto py-1">
        {filtered.length === 0 ? (
          <div className="px-4 py-8 text-center text-sm text-zinc-500 dark:text-zinc-400">
            {t('commandPalette.empty')}
          </div>
        ) : (
          <>
            {renderGroup('navigation', navItems)}
            {renderGroup('actions', actionItems)}
          </>
        )}
      </div>
    </dialog>
  );
}

import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { useEscape } from '../hooks';
import { SearchIcon } from '../icons';

export interface PaletteItem {
  id: string;
  group: string;
  title: string;
  subtitle?: string;
  keywords?: string;
  badge?: string;
  icon?: ReactNode;
  disabled?: boolean;
  run: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  items: PaletteItem[];
  onClose: () => void;
}

const MAX_VISIBLE = 60;

export function CommandPalette({ open, items, onClose }: CommandPaletteProps) {
  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  useEscape(open, onClose);

  useEffect(() => {
    if (open) {
      setQuery('');
      setActiveIndex(0);
      const timer = window.setTimeout(() => inputRef.current?.focus(), 0);
      return () => window.clearTimeout(timer);
    }
  }, [open]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const tokens = q ? q.split(/\s+/) : [];
    const matched = tokens.length
      ? items.filter((item) => {
          const haystack = `${item.title} ${item.subtitle ?? ''} ${item.keywords ?? ''} ${item.group}`.toLowerCase();
          return tokens.every((token) => haystack.includes(token));
        })
      : items;
    return matched.slice(0, MAX_VISIBLE);
  }, [items, query]);

  useEffect(() => {
    setActiveIndex((index) => (filtered.length === 0 ? 0 : Math.min(index, filtered.length - 1)));
  }, [filtered]);

  useEffect(() => {
    if (!open) return;
    const node = listRef.current?.querySelector<HTMLElement>(`#palette-item-${activeIndex}`);
    node?.scrollIntoView({ block: 'nearest' });
  }, [activeIndex, open]);

  if (!open) return null;

  const grouped: { name: string; entries: { item: PaletteItem; index: number }[] }[] = [];
  filtered.forEach((item, index) => {
    let bucket = grouped.find((g) => g.name === item.group);
    if (!bucket) {
      bucket = { name: item.group, entries: [] };
      grouped.push(bucket);
    }
    bucket.entries.push({ item, index });
  });

  const execute = (item: PaletteItem | undefined) => {
    if (!item || item.disabled) return;
    onClose();
    item.run();
  };

  const handleKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      if (filtered.length > 0) setActiveIndex((index) => (index + 1) % filtered.length);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      if (filtered.length > 0) setActiveIndex((index) => (index - 1 + filtered.length) % filtered.length);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      execute(filtered[activeIndex]);
    } else if (event.key === 'Home') {
      event.preventDefault();
      setActiveIndex(0);
    } else if (event.key === 'End') {
      event.preventDefault();
      setActiveIndex(Math.max(0, filtered.length - 1));
    }
  };

  return (
    <div
      className="palette-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className="palette" role="dialog" aria-modal="true" aria-label="Command palette">
        <div className="palette-input-row">
          <SearchIcon size={16} />
          <input
            ref={inputRef}
            className="palette-input"
            placeholder="Search skills, targets and actions…"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActiveIndex(0);
            }}
            onKeyDown={handleKeyDown}
            spellCheck={false}
            autoComplete="off"
            aria-label="Search commands"
            aria-controls="palette-list"
          />
          <kbd className="kbd">Esc</kbd>
        </div>
        <div className="palette-list" id="palette-list" role="listbox" ref={listRef}>
          {filtered.length === 0 ? (
            <div className="palette-empty">
              <strong>No matches</strong>
              <span>Try a skill name, a target, “export” or “theme”.</span>
            </div>
          ) : (
            grouped.map((group) => (
              <div key={group.name} className="palette-group">
                <div className="palette-group-label">{group.name}</div>
                {group.entries.map(({ item, index }) => (
                  <button
                    key={item.id}
                    id={`palette-item-${index}`}
                    type="button"
                    role="option"
                    aria-selected={index === activeIndex}
                    className={`palette-item ${index === activeIndex ? 'is-active' : ''}`}
                    onMouseMove={() => {
                      if (activeIndex !== index) setActiveIndex(index);
                    }}
                    onClick={() => execute(item)}
                    disabled={item.disabled}
                  >
                    <span className="palette-item-icon" aria-hidden="true">
                      {item.icon}
                    </span>
                    <span className="palette-item-text">
                      <span className="palette-item-title">{item.title}</span>
                      {item.subtitle ? <span className="palette-item-sub">{item.subtitle}</span> : null}
                    </span>
                    {item.badge ? <span className="palette-item-badge">{item.badge}</span> : null}
                    {index === activeIndex ? (
                      <kbd className="kbd palette-enter" aria-hidden="true">
                        ↵
                      </kbd>
                    ) : null}
                  </button>
                ))}
              </div>
            ))
          )}
        </div>
        <div className="palette-foot">
          <span className="palette-foot-hints">
            <kbd className="kbd">↑</kbd>
            <kbd className="kbd">↓</kbd>
            <span>navigate</span>
            <kbd className="kbd">↵</kbd>
            <span>run</span>
            <kbd className="kbd">Esc</kbd>
            <span>close</span>
          </span>
          <span className="palette-foot-count">
            {filtered.length} result{filtered.length === 1 ? '' : 's'}
          </span>
        </div>
      </div>
    </div>
  );
}

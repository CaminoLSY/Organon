import { useEffect, useRef } from 'react';

type EscapeHandler = () => void;

interface StackEntry {
  id: symbol;
  run: EscapeHandler;
}

const escapeStack: StackEntry[] = [];
let listenerAttached = false;

function handleKeydown(event: KeyboardEvent) {
  if (event.key !== 'Escape' || escapeStack.length === 0) return;
  const top = escapeStack[escapeStack.length - 1];
  event.preventDefault();
  top.run();
}

/**
 * Registers an Escape handler on a shared overlay stack. Only the most recently
 * opened overlay reacts, so nested modals / drawers / the command palette
 * close one layer at a time.
 */
export function useEscape(active: boolean, handler: EscapeHandler): void {
  const ref = useRef(handler);
  ref.current = handler;

  useEffect(() => {
    if (!active) return;
    if (!listenerAttached && typeof window !== 'undefined') {
      window.addEventListener('keydown', handleKeydown);
      listenerAttached = true;
    }
    const id = Symbol('overlay');
    escapeStack.push({ id, run: () => ref.current() });
    return () => {
      const index = escapeStack.findIndex((entry) => entry.id === id);
      if (index >= 0) escapeStack.splice(index, 1);
    };
  }, [active]);
}

export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    /* fall through to legacy path */
  }
  try {
    const area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', 'readonly');
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand('copy');
    document.body.removeChild(area);
    return ok;
  } catch {
    return false;
  }
}

export function nextFrameId(): string {
  try {
    if (typeof crypto !== 'undefined' && 'randomUUID' in crypto) return crypto.randomUUID();
  } catch {
    /* ignore */
  }
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 9)}`;
}

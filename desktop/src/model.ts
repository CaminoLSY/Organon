import type { MatrixCell, MatrixResponse, MatrixTarget } from './types';

export interface StorageGroup {
  /** Representative target id — used as API `target_id` so each physical change runs once. */
  key: string;
  repId: string;
  memberIds: string[];
  target: MatrixTarget;
  label: string;
  subLabels: string[];
  sharedNote?: string;
}

/**
 * Group local targets that point to the same physical skills directory
 * (computed by the backend's `shared_directories` canonical groups) so
 * `.agents` + `Claude Code` junctioned to it behave as ONE physical storage unit
 * with member app labels shown transparently.
 */
export function buildStorageGroups(matrix: MatrixResponse | null): StorageGroup[] {
  if (!matrix) return [];
  const locals = matrix.targets.filter((t) => !t.cloud);
  const byId = new Map(locals.map((t) => [t.id, t]));

  // Union-Find over local target ids.
  const parent = new Map<string, string>();
  for (const t of locals) parent.set(t.id, t.id);
  const find = (x: string): string => {
    let cur = x;
    while (parent.get(cur) !== cur) {
      const p = parent.get(cur)!;
      parent.set(cur, parent.get(p) ?? cur);
      cur = parent.get(cur)!;
    }
    return cur;
  };
  const union = (a: string, b: string) => {
    const ra = find(a);
    const rb = find(b);
    if (ra !== rb) parent.set(rb, ra);
  };
  for (const g of matrix.shared_directories || []) {
    const ids = (g.targets || []).filter((id) => byId.has(id));
    for (let i = 1; i < ids.length; i += 1) union(ids[0], ids[i]);
  }

  const buckets = new Map<string, MatrixTarget[]>();
  for (const t of locals) {
    const r = find(t.id);
    const arr = buckets.get(r) ?? [];
    arr.push(t);
    buckets.set(r, arr);
  }

  // Preserve matrix.targets relative order of representative items.
  const orderIndex = new Map(locals.map((t, i) => [t.id, i]));
  const groups: StorageGroup[] = [];
  for (const members of buckets.values()) {
    const sorted = [...members].sort((a, b) => {
      // Prefer concrete app harnesses over generic `.agents` storage folder as primary label.
      const aGeneric = a.kind === 'agents' ? 1 : 0;
      const bGeneric = b.kind === 'agents' ? 1 : 0;
      if (aGeneric !== bGeneric) return aGeneric - bGeneric;
      return (orderIndex.get(a.id) ?? 0) - (orderIndex.get(b.id) ?? 0);
    });
    const rep = sorted[0];
    const subLabels = sorted.slice(1).map((m) => m.label);
    groups.push({
      key: rep.id,
      repId: rep.id,
      memberIds: sorted.map((m) => m.id),
      target: rep,
      label: rep.label,
      subLabels,
      sharedNote: subLabels.length > 0 ? `与 ${subLabels.join('、')} 共用目录` : undefined,
    });
  }
  groups.sort((a, b) => (orderIndex.get(a.repId) ?? 0) - (orderIndex.get(b.repId) ?? 0));
  return groups;
}

export function cellMounted(cell?: MatrixCell): boolean {
  return Boolean(cell && cell.status !== 'missing' && cell.status !== 'broken_link');
}

export function storageCell(matrix: MatrixResponse, repId: string, skill: string): MatrixCell | undefined {
  const row = matrix.matrix_rows.find((r) => r.name === skill);
  return row?.per_target[repId];
}

export function baseEnabledInGroup(matrix: MatrixResponse, group: StorageGroup, skill: string): boolean {
  return cellMounted(storageCell(matrix, group.repId, skill));
}

export interface UiPrefs {
  developerDetails: boolean;
  themeMode: 'light' | 'dark' | 'system';
  editorSplit: boolean;
  confirmUnsaved: boolean;
  defaultView: 'list' | 'matrix';
}

export const DEFAULT_PREFS: UiPrefs = {
  developerDetails: false,
  themeMode: 'light',
  editorSplit: true,
  confirmUnsaved: true,
  defaultView: 'list',
};

const PREFS_KEY = 'organon_prefs_v2';
const ALIAS_KEY = 'organon_aliases_v1';
const FAV_KEY = 'organon_favorites_v1';

export function loadPrefs(): UiPrefs {
  try {
    const raw = localStorage.getItem(PREFS_KEY);
    if (!raw) return { ...DEFAULT_PREFS };
    const obj = JSON.parse(raw) as Partial<UiPrefs>;
    return {
      developerDetails: Boolean(obj.developerDetails),
      themeMode: obj.themeMode === 'dark' || obj.themeMode === 'system' ? obj.themeMode : 'light',
      editorSplit: obj.editorSplit !== false,
      confirmUnsaved: obj.confirmUnsaved !== false,
      defaultView: obj.defaultView === 'matrix' ? 'matrix' : 'list',
    };
  } catch {
    return { ...DEFAULT_PREFS };
  }
}

export function savePrefs(p: UiPrefs): void {
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(p));
  } catch {
    /* ignore storage restrictions */
  }
}

export function loadAliases(): Record<string, string> {
  try {
    const raw = localStorage.getItem(ALIAS_KEY);
    return raw ? (JSON.parse(raw) as Record<string, string>) : {};
  } catch {
    return {};
  }
}

export function saveAliases(a: Record<string, string>): void {
  try {
    localStorage.setItem(ALIAS_KEY, JSON.stringify(a));
  } catch {
    /* ignore */
  }
}

export function loadFavorites(): Set<string> {
  try {
    const raw = localStorage.getItem(FAV_KEY);
    return raw ? new Set(JSON.parse(raw) as string[]) : new Set();
  } catch {
    return new Set();
  }
}

export function saveFavorites(s: Set<string>): void {
  try {
    localStorage.setItem(FAV_KEY, JSON.stringify(Array.from(s)));
  } catch {
    /* ignore */
  }
}

export function formatBackupTime(iso: string): string {
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return iso;
  return new Date(t).toLocaleString('zh-CN', {
    month: 'numeric',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

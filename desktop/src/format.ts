import type {
  CellStatus,
  LinkMode,
  MatrixCell,
  MatrixData,
  MatrixRow,
  PlanPayload,
  TargetChange,
} from './types';

export const GLYPHS: Record<string, string> = {
  synced: '●',
  linked_shared: '⛓',
  drifted: '◐',
  missing: '○',
  broken_link: '!',
  exported_unverified: '↗',
  not_in_library: '•',
};

export const STATUS_LABEL: Record<string, string> = {
  synced: 'Active',
  linked_shared: 'Link',
  drifted: 'Drift',
  missing: 'Off',
  broken_link: 'Broken',
  exported_unverified: 'Export',
  not_in_library: 'Extra',
};

export const STATUS_TITLE: Record<string, string> = {
  synced: 'In sync with library',
  linked_shared: 'Active via shared link',
  drifted: 'Mounted copy differs from library',
  missing: 'Not installed on this target',
  broken_link: 'Broken link — target missing',
  exported_unverified: 'Exported — not verified active in cloud app',
  not_in_library: 'Installed on target but not in library',
};

export function cellKey(targetId: string, skill: string): string {
  return `${targetId}::${skill}`;
}

export function fallbackCell(status?: string): MatrixCell {
  const s = status ?? 'missing';
  return { status: s, glyph: GLYPHS[s] ?? '○' };
}

export function glyphFor(cell: MatrixCell | undefined): string {
  if (!cell) return '○';
  return cell.glyph || GLYPHS[cell.status] || '○';
}

export function statusLabel(status: string | undefined): string {
  if (!status) return 'Off';
  return STATUS_LABEL[status] ?? status.slice(0, 6);
}

/** Whether a cell counts as "mounted / on" for this target. */
export function isMountedCell(cell: MatrixCell | undefined): boolean {
  if (!cell) return false;
  return cell.status !== 'missing' && cell.status !== 'broken_link';
}

export function isLocalTargetCloud(target: { cloud?: boolean } | undefined): boolean {
  return Boolean(target?.cloud);
}

export function formatTokens(n: number | undefined | null): string {
  const value = Number(n ?? 0);
  if (!Number.isFinite(value)) return '0';
  if (value >= 1000) {
    const k = value / 1000;
    if (k >= 10) return `${Math.round(k)}k`;
    return `${k.toFixed(1).replace(/\.0$/, '')}k`;
  }
  return String(Math.round(value));
}

export function formatBytes(bytes: number | undefined | null): string {
  const value = Number(bytes ?? 0);
  if (!Number.isFinite(value) || value <= 0) return '0 B';
  if (value < 1024) return `${Math.round(value)} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(value < 10240 ? 1 : 0)} KB`;
  return `${(value / (1024 * 1024)).toFixed(1)} MB`;
}

export function shortHash(hash: string | undefined | null, length = 8): string {
  if (!hash) return '—';
  return hash.slice(0, length);
}

export function prettyKind(kind: string | undefined): string {
  if (!kind) return '';
  return kind.replace(/_/g, ' ');
}

export function slugify(value: string): string {
  return value
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 48);
}

export function isValidKebab(value: string): boolean {
  return /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(value);
}

export interface StagedTargetSummary {
  add: number;
  remove: number;
  total: number;
}

export interface StagedSummary {
  total: number;
  targetIds: string[];
  perTarget: Record<string, StagedTargetSummary>;
}

/** Effective staged overrides: pending entries whose value differs from the matrix baseline. */
export function effectiveOverrides(
  pendingCells: Record<string, boolean>,
  matrix: MatrixData | null,
): { targetId: string; skill: string; base: boolean; desired: boolean; inLibrary: boolean }[] {
  if (!matrix) return [];
  const out: { targetId: string; skill: string; base: boolean; desired: boolean; inLibrary: boolean }[] = [];
  for (const row of matrix.matrix_rows) {
    for (const target of matrix.targets) {
      const key = cellKey(target.id, row.name);
      if (!(key in pendingCells)) continue;
      const base = isMountedCell(row.per_target[target.id]);
      const desired = pendingCells[key];
      if (desired === base) continue;
      out.push({ targetId: target.id, skill: row.name, base, desired, inLibrary: row.in_library });
    }
  }
  return out;
}

export function summarizeStaged(pendingCells: Record<string, boolean>, matrix: MatrixData | null): StagedSummary {
  const perTarget: Record<string, StagedTargetSummary> = {};
  let total = 0;
  for (const entry of effectiveOverrides(pendingCells, matrix)) {
    total += 1;
    const bucket = perTarget[entry.targetId] ?? { add: 0, remove: 0, total: 0 };
    if (entry.desired) bucket.add += 1;
    else bucket.remove += 1;
    bucket.total += 1;
    perTarget[entry.targetId] = bucket;
  }
  return { total, targetIds: Object.keys(perTarget), perTarget };
}

/**
 * Translate staged cell toggles into the multi-target `/api/plan` payload.
 *
 * For every touched target:
 * - `skills` is the complete desired list of library skills (every library
 *   skill whose cell should be mounted);
 * - `remove_skills` lists mounted non-library entries the user explicitly
 *   toggled off;
 * - `prune_managed` stays false so unmanaged extras are never swept implicitly.
 */
export function buildPlanPayload(
  pendingCells: Record<string, boolean>,
  matrix: MatrixData | null,
  linkMode: LinkMode,
): PlanPayload {
  const changes: TargetChange[] = [];
  if (!matrix) return { changes, link_mode: linkMode };
  const overrides = effectiveOverrides(pendingCells, matrix);
  const touchedTargets = new Set(overrides.map((o) => o.targetId));
  for (const target of matrix.targets) {
    if (!touchedTargets.has(target.id)) continue;
    const skills: string[] = [];
    const removeSkills: string[] = [];
    for (const row of matrix.matrix_rows) {
      const key = cellKey(target.id, row.name);
      const base = isMountedCell(row.per_target[target.id]);
      const desired = key in pendingCells ? pendingCells[key] : base;
      if (row.in_library) {
        if (desired) skills.push(row.name);
      } else if (base && !desired) {
        removeSkills.push(row.name);
      }
    }
    changes.push({
      target_id: target.id,
      skills,
      remove_skills: removeSkills,
      prune_managed: false,
      link_mode: linkMode,
    });
  }
  return { changes, link_mode: linkMode };
}

export function rowsWithStatus(rows: MatrixRow[], status: CellStatus | string): MatrixRow[] {
  return rows.filter((row) => Object.values(row.per_target ?? {}).some((cell) => cell?.status === status));
}

export function rowHasStatus(row: MatrixRow, status: string): boolean {
  return Object.values(row.per_target ?? {}).some((cell) => cell?.status === status);
}

export function sortTargetNames(ids: string[], lookup?: Record<string, string>): string[] {
  return [...ids].sort((a, b) => (lookup?.[a] ?? a).localeCompare(lookup?.[b] ?? b));
}

export function targetKindTone(kind: string | undefined): string {
  switch (kind) {
    case 'claude':
      return 'tone-terra';
    case 'codex':
      return 'tone-teal';
    case 'opencode':
      return 'tone-blue';
    case 'gemini':
      return 'tone-violet';
    case 'cloud_claude':
    case 'chatgpt':
      return 'tone-sky';
    default:
      return 'tone-slate';
  }
}

export function compatibilityLabel(level: string | undefined): string {
  switch ((level ?? '').toLowerCase()) {
    case 'full':
      return 'Full';
    case 'partial':
      return 'Partial';
    case 'none':
    case 'unsupported':
      return 'None';
    default:
      return level ? level.charAt(0).toUpperCase() + level.slice(1) : 'Unknown';
  }
}

export function composeCommitMessage(pluginName: string, count: number): string {
  return `chore(organon): publish ${pluginName} marketplace (${count} skill${count === 1 ? '' : 's'})`;
}

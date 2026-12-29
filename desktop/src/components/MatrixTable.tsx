import type { LibrarySkill, MatrixCell, MatrixRow, MatrixTarget } from '../types';
import {
  cellKey,
  fallbackCell,
  glyphFor,
  isMountedCell,
  prettyKind,
  STATUS_TITLE,
  statusLabel,
  targetKindTone,
} from '../format';
import { CloudIcon, LayersIcon } from '../icons';

interface MatrixTableProps {
  rows: MatrixRow[];
  targets: MatrixTarget[];
  libraryByName: Record<string, LibrarySkill>;
  selectedSkill: string | null;
  pendingCells: Record<string, boolean>;
  stagedPerTarget: Record<string, { add: number; remove: number; total: number }>;
  onToggleCell: (targetId: string, skill: string) => void;
  onSelectSkill: (skill: string) => void;
  emptyTitle: string;
  emptyHint: string;
  emptyAction?: { label: string; onClick: () => void };
}

const FALLBACK_GLYPH: Record<string, string> = {
  synced: '●',
  linked_shared: '⛓',
  drifted: '◐',
  missing: '○',
  broken_link: '!',
  exported_unverified: '↗',
  not_in_library: '•',
};

function cellClass(cell: MatrixCell): string {
  return `status-${cell.status || 'missing'}`;
}

export function MatrixTable({
  rows,
  targets,
  libraryByName,
  selectedSkill,
  pendingCells,
  stagedPerTarget,
  onToggleCell,
  onSelectSkill,
  emptyTitle,
  emptyHint,
  emptyAction,
}: MatrixTableProps) {
  if (rows.length === 0) {
    return (
      <div className="matrix-card">
        <div className="empty-state">
          <div className="empty-icon" aria-hidden="true">
            <LayersIcon size={22} />
          </div>
          <h3 className="empty-title">{emptyTitle}</h3>
          <p className="empty-hint">{emptyHint}</p>
          {emptyAction ? (
            <button type="button" className="btn btn-primary" onClick={emptyAction.onClick}>
              {emptyAction.label}
            </button>
          ) : null}
        </div>
      </div>
    );
  }

  return (
    <div className="matrix-card">
      <div className="matrix-scroll">
        <table className="matrix-table" style={{ minWidth: 236 + targets.length * 102 }}>
          <thead>
            <tr>
              <th scope="col" className="col-skill">
                <div className="col-skill-head">
                  <span>Skill</span>
                  <span className="col-skill-sub">{rows.length} shown</span>
                </div>
              </th>
              {targets.map((target) => {
                const staged = stagedPerTarget[target.id]?.total ?? 0;
                return (
                  <th key={target.id} scope="col" className={`col-target ${target.cloud ? 'is-cloud' : ''}`}>
                    <div className="target-head">
                      <div className="target-head-top">
                        <span className="target-name" title={target.label}>
                          {target.label}
                        </span>
                        {target.cloud ? (
                          <span
                            className="cloud-badge"
                            title="Cloud export target — staged export only, never verified active in the cloud app"
                          >
                            <CloudIcon size={11} />
                          </span>
                        ) : null}
                      </div>
                      <div className="target-head-tags">
                        <span className={`tag tag-kind ${targetKindTone(target.kind)}`}>{prettyKind(target.kind)}</span>
                      </div>
                      <div className="target-head-sub">
                        {target.mounted_count} mounted · ~{Math.round(target.est_tokens_total).toLocaleString('en-US')} tok
                      </div>
                      {staged > 0 ? (
                        <div className="staged-col-pill" title="Staged changes for this target — not written yet">
                          {staged} staged
                        </div>
                      ) : null}
                    </div>
                  </th>
                );
              })}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => {
              const lib = libraryByName[row.name];
              const selected = selectedSkill === row.name;
              return (
                <tr key={row.name} className={selected ? 'is-selected' : undefined} data-skill={row.name}>
                  <td className="col-skill">
                    <button
                      type="button"
                      className="skill-name-btn"
                      onClick={() => onSelectSkill(row.name)}
                      title={`Open ${row.name} in the inspector`}
                    >
                      <span className="skill-name mono">{row.name}</span>
                      {!row.in_library ? (
                        <span className="tag tag-muted skill-extra-tag" title="Installed on a target but not in the library">
                          not in library
                        </span>
                      ) : null}
                    </button>
                    <p className="skill-desc" title={lib?.description || ''}>
                      {lib?.description || 'Installed on a target but not in the library.'}
                    </p>
                    <div className="skill-meta">
                      {lib ? (
                        <span className="token-pill" title="Estimated context cost: SKILL.md bytes / 4 (heuristic)">
                          ~{lib.est_tokens} tok
                        </span>
                      ) : null}
                      {lib && lib.files_count > 0 ? <span className="skill-meta-item">{lib.files_count} files</span> : null}
                      {lib && lib.audit?.status === 'warn' ? (
                        <span
                          className="audit-dot audit-warn"
                          title={`Static audit: ${lib.audit.warnings} warning(s)`}
                        >
                          {lib.audit.warnings} warn
                        </span>
                      ) : null}
                      {lib && lib.audit?.status === 'error' ? (
                        <span className="audit-dot audit-error" title={`Static audit: ${lib.audit.errors} error(s)`}>
                          {lib.audit.errors} err
                        </span>
                      ) : null}
                    </div>
                  </td>
                  {targets.map((target) => {
                    const cell = row.per_target[target.id] ?? fallbackCell('missing');
                    const base = isMountedCell(cell);
                    const key = cellKey(target.id, row.name);
                    const hasPending = key in pendingCells;
                    const desired = hasPending ? pendingCells[key] : base;
                    const staged = hasPending && desired !== base;

                    let glyph = glyphFor(cell) || FALLBACK_GLYPH[cell.status] || '○';
                    let label = statusLabel(cell.status);
                    let className = `cell-btn ${cellClass(cell)}`;
                    const baseTitle = `${target.label} · ${
                      cell.detail || STATUS_TITLE[cell.status] || cell.status
                    }${cell.entry_kind ? ` (${cell.entry_kind})` : ''}`;
                    let title = `${baseTitle} — click to ${desired ? 'turn off' : 'turn on'} (stages a change)`;

                    if (staged) {
                      if (desired) {
                        glyph = '●';
                        label = '+ Add';
                        className = 'cell-btn staged staged-on';
                        title = `Staged: install ${row.name} on ${target.label}. Click to undo staging.`;
                      } else {
                        glyph = '○';
                        label = '− Off';
                        className = 'cell-btn staged staged-off';
                        title = `Staged: remove ${row.name} from ${target.label}. Click to undo staging.`;
                      }
                    }

                    return (
                      <td key={target.id} className={`col-target ${target.cloud ? 'is-cloud' : ''}`}>
                        <button
                          type="button"
                          className={className}
                          onClick={() => onToggleCell(target.id, row.name)}
                          title={title}
                          aria-label={`${row.name} on ${target.label}: ${label}. ${title}`}
                          aria-pressed={staged ? true : undefined}
                        >
                          <span className="cell-glyph" aria-hidden="true">
                            {glyph}
                          </span>
                          <span className="cell-label">{label}</span>
                        </button>
                      </td>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <div className="matrix-legend" aria-label="Legend">
        <span className="legend-item">
          <span className="legend-glyph status-synced">●</span> Active
        </span>
        <span className="legend-item">
          <span className="legend-glyph status-linked_shared">⛓</span> Linked / shared
        </span>
        <span className="legend-item">
          <span className="legend-glyph status-drifted">◐</span> Drifted
        </span>
        <span className="legend-item">
          <span className="legend-glyph status-missing">○</span> Not installed
        </span>
        <span className="legend-item">
          <span className="legend-glyph status-exported_unverified">↗</span> Exported (unverified)
        </span>
        <span className="legend-item">
          <span className="legend-glyph status-broken_link">!</span> Broken link
        </span>
        <span className="legend-item">
          <span className="legend-glyph status-not_in_library">•</span> Not in library
        </span>
      </div>
    </div>
  );
}

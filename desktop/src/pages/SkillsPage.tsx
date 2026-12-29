import { useMemo, type RefObject } from 'react';
import type {
  AppState,
  Collection,
  LibrarySkill,
  LinkMode,
  MatrixData,
  MatrixTarget,
  SkillDetail,
} from '../types';
import type { StagedSummary } from '../format';
import { prettyKind, rowHasStatus, rowsWithStatus } from '../format';
import { MatrixTable } from '../components/MatrixTable';
import { SkillInspector } from '../components/SkillInspector';
import { StagingBar } from '../components/StagingBar';
import { ChevronDownIcon, CloseIcon, CloudIcon, PlusIcon, SearchIcon, SlidersIcon, TrashIcon, WarningIcon } from '../icons';

export type MatrixFilter = 'all' | 'updates' | 'conflicts' | 'broken';

interface SkillsPageProps {
  state: AppState;
  matrix: MatrixData;
  filter: MatrixFilter;
  onFilterChange: (filter: MatrixFilter) => void;
  search: string;
  onSearchChange: (value: string) => void;
  searchInputRef: RefObject<HTMLInputElement | null>;
  showCloud: boolean;
  onToggleShowCloud: () => void;
  activeCollection: string | null;
  onClearCollection: () => void;
  onDeleteCollection: (name: string) => void;
  selectedSkill: string | null;
  onSelectSkill: (skill: string) => void;
  onCloseInspector: () => void;
  inspectorOpen: boolean;
  onToggleInspector: () => void;
  detail: SkillDetail | null;
  detailLoading: boolean;
  detailError: string | null;
  onRetryDetail: () => void;
  pendingCells: Record<string, boolean>;
  onToggleCell: (targetId: string, skill: string) => void;
  linkMode: LinkMode;
  onChangeLinkMode: (mode: LinkMode) => void;
  staged: StagedSummary;
  onDiscardStaged: () => void;
  onPreview: () => void;
  previewBusy: boolean;
  onNewSkill: () => void;
  collectionTargetId: string;
  onCollectionTargetChange: (targetId: string) => void;
  onStageCollection: (collection: Collection, targetId?: string) => void;
  onInstallAllLocal: (skill: string) => void;
  onTurnOffEverywhere: (skill: string) => void;
  onExportZip: (skill: string) => void;
  onCopy: (text: string, label: string) => void;
}

export function SkillsPage({
  state,
  matrix,
  filter,
  onFilterChange,
  search,
  onSearchChange,
  searchInputRef,
  showCloud,
  onToggleShowCloud,
  activeCollection,
  onClearCollection,
  onDeleteCollection,
  selectedSkill,
  onSelectSkill,
  onCloseInspector,
  inspectorOpen,
  onToggleInspector,
  detail,
  detailLoading,
  detailError,
  onRetryDetail,
  pendingCells,
  onToggleCell,
  linkMode,
  onChangeLinkMode,
  staged,
  onDiscardStaged,
  onPreview,
  previewBusy,
  onNewSkill,
  collectionTargetId,
  onCollectionTargetChange,
  onStageCollection,
  onInstallAllLocal,
  onTurnOffEverywhere,
  onExportZip,
  onCopy,
}: SkillsPageProps) {
  const allRows = matrix.matrix_rows ?? [];
  const allTargets = matrix.targets ?? [];
  const library = matrix.library ?? [];
  const conflicts = matrix.conflicts ?? [];

  const libraryByName = useMemo(() => {
    const map: Record<string, LibrarySkill> = {};
    for (const skill of library) map[skill.name] = skill;
    return map;
  }, [library]);

  const visibleTargets = useMemo(
    () => allTargets.filter((target) => showCloud || !target.cloud),
    [allTargets, showCloud],
  );

  const counts = useMemo(() => {
    const updates = rowsWithStatus(allRows, 'drifted').length;
    const broken = Number(matrix.summary?.broken_links ?? 0) || rowsWithStatus(allRows, 'broken_link').length;
    return {
      all: allRows.length,
      updates,
      conflicts: conflicts.length,
      broken,
    };
  }, [allRows, conflicts, matrix.summary]);

  const collection = activeCollection ? state.collections.find((c) => c.name === activeCollection) ?? null : null;
  const activeCollectionMissing = Boolean(activeCollection) && !collection;

  const filteredRows = useMemo(() => {
    let rows = allRows;
    if (collection) rows = rows.filter((row) => collection.skills.includes(row.name));
    if (filter === 'updates') rows = rows.filter((row) => rowHasStatus(row, 'drifted'));
    if (filter === 'conflicts') {
      const flagged = new Set(conflicts.flatMap((c) => c.skills ?? []));
      rows = rows.filter((row) => flagged.has(row.name));
    }
    if (filter === 'broken') rows = rows.filter((row) => rowHasStatus(row, 'broken_link'));
    const query = search.trim().toLowerCase();
    if (query) {
      rows = rows.filter(
        (row) =>
          row.name.toLowerCase().includes(query) ||
          (libraryByName[row.name]?.description ?? '').toLowerCase().includes(query),
      );
    }
    return rows;
  }, [allRows, collection, conflicts, filter, libraryByName, search]);

  const selectedLibrarySkill = selectedSkill ? libraryByName[selectedSkill] ?? null : null;
  const selectedRow = selectedSkill ? allRows.find((row) => row.name === selectedSkill) ?? null : null;
  const localTargetCount = allTargets.filter((target) => !target.cloud).length;
  const cloudTargetCount = allTargets.length - localTargetCount;

  const hasActiveFilter = filter !== 'all' || search.trim().length > 0 || Boolean(collection);
  const clearAllFilters = () => {
    onSearchChange('');
    onFilterChange('all');
    if (activeCollection) onClearCollection();
  };

  let emptyTitle = 'No skills yet';
  let emptyHint = 'Create your first skill to start building one library for every agent harness.';
  if (allRows.length > 0) {
    if (search.trim()) {
      emptyTitle = `No skills match “${search.trim()}”`;
      emptyHint = 'Try a shorter name or clear the filters to see everything again.';
    } else if (filter === 'updates') {
      emptyTitle = 'Everything is in sync';
      emptyHint = 'No target has drifted from the library version right now.';
    } else if (filter === 'conflicts') {
      emptyTitle = 'No static conflicts';
      emptyHint = 'No description overlaps or name mismatches were flagged by the static checks.';
    } else if (filter === 'broken') {
      emptyTitle = 'No broken links';
      emptyHint = 'Every symlink and junction target currently resolves.';
    } else if (collection) {
      emptyTitle = 'Collection is empty';
      emptyHint = 'This collection does not reference any skill that is still in the library.';
    } else {
      emptyTitle = 'No skills to show';
      emptyHint = 'Adjust the filters to bring skills back into the matrix.';
    }
  }

  const conflictSkillsFor = (names: string[]) => names.join(' · ');

  return (
    <div className="skills-page">
      <div className="skills-layout">
        <div className="matrix-pane">
          <div className="toolbar">
            <div className="filter-pills" role="tablist" aria-label="Filter skills">
              <button
                type="button"
                role="tab"
                aria-selected={filter === 'all'}
                className={`filter-pill ${filter === 'all' ? 'is-active' : ''}`}
                onClick={() => onFilterChange('all')}
              >
                All <span className="filter-count">{counts.all}</span>
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={filter === 'updates'}
                className={`filter-pill filter-updates ${filter === 'updates' ? 'is-active' : ''} ${
                  counts.updates > 0 ? 'has-items' : ''
                }`}
                onClick={() => onFilterChange('updates')}
                title="Skills whose mounted copy differs from the library"
              >
                Updates <span className="filter-count">{counts.updates}</span>
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={filter === 'conflicts'}
                className={`filter-pill filter-conflicts ${filter === 'conflicts' ? 'is-active' : ''} ${
                  counts.conflicts > 0 ? 'has-items' : ''
                }`}
                onClick={() => onFilterChange('conflicts')}
                title="Static description overlaps and name mismatches (heuristic)"
              >
                Conflicts <span className="filter-count">{counts.conflicts}</span>
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={filter === 'broken'}
                className={`filter-pill filter-broken ${filter === 'broken' ? 'is-active' : ''} ${
                  counts.broken > 0 ? 'has-items' : ''
                }`}
                onClick={() => onFilterChange('broken')}
                title="Symlinks or junctions whose target is missing"
              >
                Broken links <span className="filter-count">{counts.broken}</span>
              </button>
            </div>

            <div className="toolbar-spacer" />

            <div className="search-box">
              <SearchIcon size={14} />
              <input
                id="matrix-filter"
                ref={searchInputRef}
                className="search-input"
                placeholder="Filter skills..."
                value={search}
                onChange={(event) => onSearchChange(event.target.value)}
                spellCheck={false}
                autoComplete="off"
                aria-label="Filter skills in the matrix"
              />
              {search ? (
                <button type="button" className="search-clear" onClick={() => onSearchChange('')} aria-label="Clear filter">
                  <CloseIcon size={12} />
                </button>
              ) : (
                <kbd className="kbd" title="Press / to focus the filter">
                  /
                </kbd>
              )}
            </div>

            <button type="button" className="btn btn-primary" onClick={onNewSkill}>
              <PlusIcon size={14} /> New Skill
            </button>
            {!inspectorOpen ? (
              <button type="button" className="btn btn-ghost" onClick={onToggleInspector} title="Show inspector panel">
                <SlidersIcon size={14} /> Inspector
              </button>
            ) : null}
          </div>

          <div className="toolbar toolbar-secondary">
            <div className="collection-loader" role="group" aria-label="Load collection onto a target">
              <span className="toolbar-label">Collection</span>
              <div className="select-wrap">
                <select
                  className="select select-sm"
                  value=""
                  onChange={(event) => {
                    const name = event.target.value;
                    const chosen = state.collections.find((c) => c.name === name);
                    if (chosen) onStageCollection(chosen, collectionTargetId || undefined);
                    event.target.value = '';
                  }}
                  aria-label="Load collection into staged changes"
                  disabled={state.collections.length === 0}
                >
                  <option value="">Load collection…</option>
                  {state.collections.map((c) => (
                    <option key={c.name} value={c.name}>
                      {c.name} ({c.skills.length})
                    </option>
                  ))}
                </select>
                <ChevronDownIcon size={13} className="select-caret" />
              </div>
              <span className="toolbar-arrow" aria-hidden="true">
                →
              </span>
              <div className="select-wrap">
                <select
                  className="select select-sm"
                  value={collectionTargetId || allTargets[0]?.id || ''}
                  onChange={(event) => onCollectionTargetChange(event.target.value)}
                  aria-label="Target for collection"
                  disabled={allTargets.length === 0}
                >
                  {allTargets.map((target) => (
                    <option key={target.id} value={target.id}>
                      {target.label}
                    </option>
                  ))}
                </select>
                <ChevronDownIcon size={13} className="select-caret" />
              </div>
            </div>

            <div className="toolbar-spacer" />

            <button
              type="button"
              className={`toggle-chip ${showCloud ? 'is-on' : ''}`}
              onClick={onToggleShowCloud}
              aria-pressed={showCloud}
              title={showCloud ? 'Hide cloud export columns' : 'Show cloud export columns'}
            >
              <CloudIcon size={13} /> Cloud targets {showCloud ? 'shown' : 'hidden'}
            </button>
            <span className="toolbar-summary" title={matrix.summary?.est_tokens_note}>
              {library.length} skill{library.length === 1 ? '' : 's'} · {localTargetCount} local
              {cloudTargetCount > 0 ? ` + ${cloudTargetCount} cloud` : ''}
            </span>
          </div>

          {activeCollection && collection ? (
            <div className="collection-banner">
              <div className="collection-banner-main">
                <span className="collection-banner-title">
                  Collection <strong>{collection.name}</strong>
                </span>
                <span className="collection-banner-count">
                  {collection.skills.length} skill{collection.skills.length === 1 ? '' : 's'}
                </span>
                {collection.description ? <span className="collection-banner-desc">{collection.description}</span> : null}
              </div>
              <div className="collection-banner-actions">
                <button
                  type="button"
                  className="btn btn-sm btn-soft-teal"
                  onClick={() => onStageCollection(collection, collectionTargetId || allTargets[0]?.id)}
                  disabled={allTargets.length === 0}
                >
                  Stage on{' '}
                  {allTargets.find((t) => t.id === collectionTargetId)?.label ?? allTargets[0]?.label ?? 'target'}
                </button>
                <button type="button" className="btn btn-sm btn-ghost" onClick={onClearCollection}>
                  Show all skills
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-ghost btn-danger-text"
                  onClick={() => onDeleteCollection(collection.name)}
                  title="Delete this collection (does not delete skills)"
                >
                  <TrashIcon size={13} />
                </button>
              </div>
            </div>
          ) : null}
          {activeCollectionMissing ? (
            <div className="collection-banner">
              <div className="collection-banner-main">
                <span className="collection-banner-title">
                  Collection <strong>{activeCollection}</strong> no longer exists
                </span>
              </div>
              <button type="button" className="btn btn-sm btn-ghost" onClick={onClearCollection}>
                Show all skills
              </button>
            </div>
          ) : null}

          {conflicts.length > 0 && (filter === 'conflicts' || filter === 'all') ? (
            <div className="conflict-banner" role="note">
              <WarningIcon size={15} />
              <div className="conflict-banner-body">
                <div className="conflict-banner-title">
                  {conflicts.length} static conflict{conflicts.length === 1 ? '' : 's'} flagged
                  <span className="tag tag-amber">heuristic</span>
                </div>
                <div className="conflict-banner-list">
                  {conflicts.map((conflict, index) => (
                    <button
                      key={`${conflict.type}-${index}`}
                      type="button"
                      className="conflict-chip"
                      title={conflict.detail}
                      onClick={() => onSearchChange(conflict.skills[0] ?? '')}
                    >
                      <span className="conflict-chip-type">{conflict.type.replace(/_/g, ' ')}</span>
                      <span className="mono">{conflictSkillsFor(conflict.skills)}</span>
                    </button>
                  ))}
                </div>
                <p className="conflict-banner-note">
                  Static keyword overlap only — a prompt for review, not a claim about model behavior.
                </p>
              </div>
            </div>
          ) : null}

          <MatrixTable
            rows={filteredRows}
            targets={visibleTargets}
            libraryByName={libraryByName}
            selectedSkill={selectedSkill}
            pendingCells={pendingCells}
            stagedPerTarget={staged.perTarget}
            onToggleCell={onToggleCell}
            onSelectSkill={onSelectSkill}
            emptyTitle={emptyTitle}
            emptyHint={emptyHint}
            emptyAction={
              allRows.length === 0
                ? { label: 'New Skill', onClick: onNewSkill }
                : hasActiveFilter
                  ? { label: 'Clear filters', onClick: clearAllFilters }
                  : undefined
            }
          />

          {visibleTargets.length === 0 && allRows.length > 0 ? (
            <div className="info-strip">
              Cloud columns are hidden — turn on “Cloud targets” to see export mirrors again.
            </div>
          ) : null}
        </div>

        {inspectorOpen ? (
          <SkillInspector
            skillName={selectedSkill}
            librarySkill={selectedLibrarySkill}
            matrixRow={selectedRow}
            matrix={matrix}
            detail={detail}
            detailLoading={detailLoading}
            detailError={detailError}
            onRetryDetail={onRetryDetail}
            conflicts={conflicts}
            onInstallAllLocal={() => selectedSkill && onInstallAllLocal(selectedSkill)}
            onTurnOffEverywhere={() => selectedSkill && onTurnOffEverywhere(selectedSkill)}
            onExportZip={() => selectedSkill && onExportZip(selectedSkill)}
            onClose={onCloseInspector}
            onCopy={onCopy}
          />
        ) : null}
      </div>

      <StagingBar
        staged={staged}
        linkMode={linkMode}
        onChangeLinkMode={onChangeLinkMode}
        onDiscard={onDiscardStaged}
        onPreview={onPreview}
        previewBusy={previewBusy}
      />
    </div>
  );
}

/** Small helper kept here so target cards on other pages can reuse the kind list. */
export const KNOWN_KINDS = [
  'claude',
  'codex',
  'opencode',
  'gemini',
  'cursor',
  'agents',
  'custom',
  'cloud_claude',
  'chatgpt',
] as const;

export function describeTarget(target: MatrixTarget): string {
  return `${target.label} · ${prettyKind(target.kind)}${target.cloud ? ' (cloud)' : ''}`;
}

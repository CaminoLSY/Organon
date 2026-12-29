import type { AppState, MatrixData, PageKey } from '../types';
import {
  ExportIcon,
  GridIcon,
  LayersIcon,
  LogoMark,
  PlusIcon,
  SearchIcon,
  ShieldIcon,
  WarningIcon,
} from '../icons';

interface SidebarProps {
  page: PageKey;
  state: AppState | null;
  matrix: MatrixData | null;
  activeCollection: string | null;
  onNavigate: (page: PageKey) => void;
  onOpenCollection: (name: string) => void;
  onNewCollection: () => void;
  onOpenPalette: () => void;
}

const DOT_TONES = ['dot-teal', 'dot-amber', 'dot-violet', 'dot-blue', 'dot-rose', 'dot-emerald'];

export function Sidebar({
  page,
  state,
  matrix,
  activeCollection,
  onNavigate,
  onOpenCollection,
  onNewCollection,
  onOpenPalette,
}: SidebarProps) {
  const libraryCount = matrix?.summary.library_count ?? null;
  const collections = state?.collections ?? [];
  const targets = state?.targets ?? [];
  const sharedCount = matrix?.shared_directories?.length ?? 0;

  return (
    <aside className="sidebar" aria-label="Primary">
      <div className="brand">
        <div className="brand-tile" aria-hidden="true">
          <LogoMark size={22} />
        </div>
        <div className="brand-text">
          <div className="brand-name">Organon</div>
          <div className="brand-tagline">One library. Every agent.</div>
        </div>
      </div>

      <button type="button" className="palette-trigger" onClick={onOpenPalette}>
        <SearchIcon size={14} />
        <span className="palette-trigger-label">Search skills...</span>
        <kbd className="kbd kbd-dark">⌘K</kbd>
      </button>

      <nav className="nav" aria-label="Library">
        <div className="nav-label">Library</div>
        <button
          type="button"
          className={`nav-item ${page === 'skills' && !activeCollection ? 'is-active' : ''}`}
          onClick={() => onNavigate('skills')}
        >
          <LayersIcon size={15} />
          <span className="nav-item-text">Skills</span>
          {libraryCount !== null ? <span className="nav-count">{libraryCount}</span> : null}
        </button>
        <button
          type="button"
          className={`nav-item ${page === 'export' ? 'is-active' : ''}`}
          onClick={() => onNavigate('export')}
        >
          <ExportIcon size={15} />
          <span className="nav-item-text">Export &amp; Cloud</span>
        </button>
        <button
          type="button"
          className={`nav-item ${page === 'targets' ? 'is-active' : ''}`}
          onClick={() => onNavigate('targets')}
        >
          <GridIcon size={15} />
          <span className="nav-item-text">Targets</span>
          {targets.length > 0 ? <span className="nav-count">{targets.length}</span> : null}
        </button>
      </nav>

      <nav className="nav nav-collections" aria-label="Collections">
        <div className="nav-label">Collections</div>
        <div className="collection-list">
          {collections.length === 0 ? <div className="nav-empty">No collections yet</div> : null}
          {collections.map((collection, index) => (
            <button
              key={collection.name}
              type="button"
              className={`nav-item nav-collection ${
                page === 'skills' && activeCollection === collection.name ? 'is-active' : ''
              }`}
              onClick={() => onOpenCollection(collection.name)}
              title={collection.description || collection.name}
            >
              <span className={`collection-dot ${DOT_TONES[index % DOT_TONES.length]}`} aria-hidden="true" />
              <span className="nav-item-text">{collection.name}</span>
              <span className="nav-count">{collection.skills?.length ?? 0}</span>
            </button>
          ))}
        </div>
        <button type="button" className="nav-new-collection" onClick={onNewCollection}>
          <PlusIcon size={13} />
          <span>New collection</span>
        </button>
      </nav>

      <div className="machine-card">
        <div className="machine-title">This machine</div>
        <div className="machine-row">
          <ShieldIcon size={13} />
          <span>Local-first</span>
          <span className="machine-ok" aria-hidden="true" />
        </div>
        <div className="machine-row">
          <span className="machine-glyph" aria-hidden="true">
            ∞
          </span>
          <span>Offline core</span>
          <span className="machine-ok" aria-hidden="true" />
        </div>
        <div className="machine-row">
          <GridIcon size={13} />
          <span>
            {targets.length} harness target{targets.length === 1 ? '' : 's'}
          </span>
        </div>
        {sharedCount > 0 ? (
          <div
            className="machine-row machine-warn"
            title="Some harness directories are junctions to the same folder"
          >
            <WarningIcon size={13} />
            <span>
              {sharedCount} shared directory group{sharedCount === 1 ? '' : 's'}
            </span>
          </div>
        ) : null}
        {state ? (
          <div className="machine-foot" title="Open workspace and library">
            <span>
              workspace <code>{state.workspace_label}</code>
            </span>
            <span>
              library <code>{state.library_label}</code>
            </span>
          </div>
        ) : null}
      </div>
    </aside>
  );
}

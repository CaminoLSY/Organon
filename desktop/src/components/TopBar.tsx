import type { AppState } from '../types';
import { MoonIcon, RefreshIcon, ShieldIcon, SunIcon } from '../icons';

interface TopBarProps {
  title: string;
  subtitle: string;
  theme: 'light' | 'dark';
  onToggleTheme: () => void;
  refreshing: boolean;
  onRescan: () => void;
  state: AppState | null;
}

export function TopBar({ title, subtitle, theme, onToggleTheme, refreshing, onRescan, state }: TopBarProps) {
  return (
    <header className="topbar">
      <div className="topbar-heading">
        <h1 className="topbar-title">{title}</h1>
        <p className="topbar-subtitle">{subtitle}</p>
      </div>
      <div className="topbar-actions">
        {state ? (
          <span className="label-pill" title="Workspace and library currently open">
            <span className="label-pill-key">workspace</span> {state.workspace_label}
            <span className="label-pill-sep">/</span>
            <span className="label-pill-key">library</span> {state.library_label}
          </span>
        ) : null}
        <span className="status-pill" title="Every applied change is backed up first and can be rolled back">
          <ShieldIcon size={13} />
          Backed up on apply
        </span>
        <button
          type="button"
          className="btn btn-ghost btn-icon"
          onClick={onToggleTheme}
          title={`Switch to ${theme === 'dark' ? 'light' : 'dark'} theme`}
          aria-label={`Switch to ${theme === 'dark' ? 'light' : 'dark'} theme`}
        >
          {theme === 'dark' ? <SunIcon size={15} /> : <MoonIcon size={15} />}
          <span className="btn-icon-label">{theme === 'dark' ? 'Light' : 'Dark'}</span>
        </button>
        <button type="button" className="btn btn-ghost" onClick={onRescan} disabled={refreshing} title="Reload state and matrix from disk">
          <RefreshIcon size={14} className={refreshing ? 'spin' : undefined} />
          {refreshing ? 'Rescanning…' : 'Rescan'}
        </button>
      </div>
    </header>
  );
}

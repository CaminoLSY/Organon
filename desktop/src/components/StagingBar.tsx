import type { LinkMode } from '../types';
import type { StagedSummary } from '../format';
import { ArrowRightIcon } from '../icons';

interface StagingBarProps {
  staged: StagedSummary;
  linkMode: LinkMode;
  onChangeLinkMode: (mode: LinkMode) => void;
  onDiscard: () => void;
  onPreview: () => void;
  previewBusy: boolean;
}

const MODES: { value: LinkMode; label: string; hint: string }[] = [
  { value: 'copy', label: 'Copy', hint: 'New skills are installed as copied folders (converts existing links on update)' },
  { value: 'link', label: 'Link', hint: 'New skills are linked to the library where supported (converts copies on update)' },
  { value: 'auto', label: 'Auto', hint: 'Keep existing link/copy types unchanged; link new skills on Unix, copy on Windows (default)' },
];

export function StagingBar({ staged, linkMode, onChangeLinkMode, onDiscard, onPreview, previewBusy }: StagingBarProps) {
  if (staged.total === 0) return null;
  const targetCount = staged.targetIds.length;
  return (
    <div className="staging-bar" role="region" aria-label="Staged changes">
      <div className="staging-summary">
        <span className="staging-pulse" aria-hidden="true" />
        <div className="staging-text">
          <strong>
            {staged.total} staged change{staged.total === 1 ? '' : 's'}
          </strong>
          <span>
            across {targetCount} harness target{targetCount === 1 ? '' : 's'}
          </span>
        </div>
      </div>
      <div className="staging-mode" role="group" aria-label="Link mode">
        <span className="staging-mode-label">Mode</span>
        <div className="segmented">
          {MODES.map((mode) => (
            <button
              key={mode.value}
              type="button"
              className={`segmented-btn ${linkMode === mode.value ? 'is-active' : ''}`}
              onClick={() => onChangeLinkMode(mode.value)}
              title={mode.hint}
              aria-pressed={linkMode === mode.value}
            >
              {mode.label}
            </button>
          ))}
        </div>
      </div>
      <div className="staging-actions">
        <button type="button" className="btn btn-ghost" onClick={onDiscard} disabled={previewBusy}>
          Discard
        </button>
        <button type="button" className="btn btn-primary" onClick={onPreview} disabled={previewBusy}>
          {previewBusy ? <span className="spinner spinner-sm" aria-hidden="true" /> : null}
          Preview changes
          <ArrowRightIcon size={14} />
        </button>
      </div>
    </div>
  );
}

import { useMemo, useState } from 'react';
import { apiCall, errorMessage } from '../api';
import type { AppState, MatrixData, MatrixTarget, PushToast, TargetSpec } from '../types';
import { formatTokens, prettyKind, targetKindTone } from '../format';
import { ConfirmModal } from '../components/Modal';
import {
  CheckIcon,
  ChevronDownIcon,
  CloudIcon,
  CopyIcon,
  FolderIcon,
  GridIcon,
  PlusIcon,
  RefreshIcon,
  TrashIcon,
  WarningIcon,
} from '../icons';

interface TargetsPageProps {
  state: AppState;
  matrix: MatrixData;
  pushToast: PushToast;
  onRefresh: () => Promise<void>;
  onCopy: (text: string, label: string) => void;
}

interface Preset {
  id: string;
  label: string;
  kind: string;
  skills_dir: string;
  cloud: boolean;
  note: string;
}

// Ids are suffixed with "-project" / "-export" so workspace-scoped presets never
// collide with home-directory targets added through Auto-discover.
const PRESETS: Preset[] = [
  { id: 'claude-project', label: 'Claude Code', kind: 'claude', skills_dir: '.claude/skills', cloud: false, note: 'Project-scoped Claude Code skills' },
  { id: 'codex-project', label: 'Codex', kind: 'codex', skills_dir: '.codex/skills', cloud: false, note: 'Project-scoped Codex skills' },
  { id: 'opencode-project', label: 'OpenCode', kind: 'opencode', skills_dir: '.opencode/skills', cloud: false, note: 'Project-scoped OpenCode skills' },
  { id: 'gemini-project', label: 'Gemini CLI', kind: 'gemini', skills_dir: '.gemini/skills', cloud: false, note: 'Project-scoped Gemini skills' },
  { id: 'agents-project', label: '.agents', kind: 'agents', skills_dir: '.agents/skills', cloud: false, note: 'Shared .agents convention' },
  { id: 'claude-web-export', label: 'Claude Web (export)', kind: 'cloud_claude', skills_dir: '.organon/cloud-exports/claude-web/skills', cloud: true, note: 'Local staging mirror for claude.ai uploads' },
  { id: 'chatgpt-export', label: 'ChatGPT (export)', kind: 'chatgpt', skills_dir: '.organon/cloud-exports/chatgpt/skills', cloud: true, note: 'Local staging mirror for ChatGPT uploads' },
];

const TARGET_KINDS = ['claude', 'codex', 'opencode', 'gemini', 'cursor', 'agents', 'custom', 'cloud_claude', 'chatgpt'];

const CLOUD_KINDS = new Set(['cloud_claude', 'chatgpt']);

interface MergedTarget {
  spec: TargetSpec;
  info?: MatrixTarget;
  path: string;
}

export function TargetsPage({ state, matrix, pushToast, onRefresh, onCopy }: TargetsPageProps) {
  const [presetOpen, setPresetOpen] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [discovering, setDiscovering] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<MergedTarget | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);

  const [formId, setFormId] = useState('');
  const [formLabel, setFormLabel] = useState('');
  const [formKind, setFormKind] = useState('claude');
  const [formDir, setFormDir] = useState('');
  const [formCloud, setFormCloud] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);

  const matrixTargets = matrix.targets ?? [];
  const sharedDirectories = matrix.shared_directories ?? [];

  const targets: MergedTarget[] = useMemo(() => {
    const infoById = new Map(matrixTargets.map((t) => [t.id, t]));
    const specs: TargetSpec[] = state.targets?.length
      ? state.targets
      : matrixTargets.map((t) => ({ id: t.id, label: t.label, kind: t.kind, cloud: t.cloud }));
    return specs.map((spec) => {
      const info = infoById.get(spec.id);
      const path = spec.skills_dir || info?.skills_dir || info?.install_dir_label || '—';
      return { spec, info, path };
    });
  }, [state.targets, matrixTargets]);

  const labelById = useMemo(() => {
    const map: Record<string, string> = {};
    for (const t of targets) map[t.spec.id] = t.spec.label;
    return map;
  }, [targets]);

  const discover = async () => {
    setDiscovering(true);
    try {
      const before = new Set(state.targets.map((t) => t.id));
      const res = await apiCall<AppState>('POST', '/api/targets/discover', {});
      const added = (res?.targets ?? []).filter((t) => !before.has(t.id)).length;
      await onRefresh();
      pushToast({
        kind: added > 0 ? 'success' : 'info',
        title: added > 0 ? `Discovered ${added} new target${added === 1 ? '' : 's'}` : 'No new targets found',
        message:
          added > 0
            ? 'Conventional harness folders under your home directory were added.'
            : 'Every conventional harness folder found under your home directory is already listed.',
      });
    } catch (err) {
      pushToast({ kind: 'error', title: 'Discovery failed', message: errorMessage(err) });
    } finally {
      setDiscovering(false);
    }
  };

  const addPreset = async (preset: Preset) => {
    setBusyKey(`preset:${preset.id}`);
    try {
      await apiCall<AppState>('POST', '/api/targets', {
        id: preset.id,
        label: preset.label,
        kind: preset.kind,
        skills_dir: preset.skills_dir,
        cloud: preset.cloud,
      });
      await onRefresh();
      setPresetOpen(false);
      pushToast({
        kind: 'success',
        title: `Added ${preset.label}`,
        message: preset.cloud ? 'Cloud export mirror created under .organon/cloud-exports.' : `Points at ${preset.skills_dir} inside the workspace.`,
      });
    } catch (err) {
      pushToast({ kind: 'error', title: `Could not add ${preset.label}`, message: errorMessage(err) });
    } finally {
      setBusyKey(null);
    }
  };

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    setDeleteBusy(true);
    try {
      await apiCall<AppState>('POST', '/api/targets/delete', { id: deleteTarget.spec.id });
      await onRefresh();
      pushToast({
        kind: 'success',
        title: `Removed ${deleteTarget.spec.label} from Organon`,
        message: 'Target list only — skill files on disk were not touched.',
      });
      setDeleteTarget(null);
    } catch (err) {
      pushToast({ kind: 'error', title: 'Could not remove target', message: errorMessage(err) });
    } finally {
      setDeleteBusy(false);
    }
  };

  const submitCustom = async () => {
    setFormError(null);
    const id = formId.trim();
    const label = formLabel.trim();
    const dir = formDir.trim();
    if (!/^[a-z0-9]+(?:[-_][a-z0-9]+)*$/.test(id)) {
      setFormError('Target id must be a lowercase slug, e.g. "team-agents".');
      return;
    }
    if (!label) {
      setFormError('Give the target a display label.');
      return;
    }
    if (!dir) {
      setFormError('Enter a skills directory (relative to the workspace or inside allowed roots).');
      return;
    }
    setBusyKey('custom');
    try {
      await apiCall<AppState>('POST', '/api/targets', {
        id,
        label,
        kind: formKind,
        skills_dir: dir,
        cloud: formCloud || CLOUD_KINDS.has(formKind),
      });
      await onRefresh();
      pushToast({ kind: 'success', title: `Added ${label}`, message: `Watching ${dir}` });
      setFormId('');
      setFormLabel('');
      setFormDir('');
      setFormCloud(false);
      setFormKind('claude');
    } catch (err) {
      setFormError(errorMessage(err));
    } finally {
      setBusyKey(null);
    }
  };

  const joinLabels = (ids: string[]) => ids.map((id) => labelById[id] ?? id);

  return (
    <div className="page-body targets-page">
      <section className="targets-hero card card-pad">
        <div className="targets-hero-text">
          <h2 className="card-title">Harness targets</h2>
          <p className="card-desc">
            Each target is a skills directory Organon can inspect and switch. Cloud targets are local staging mirrors —
            their state is always <em>exported, unverified</em>.
          </p>
        </div>
        <div className="targets-hero-actions">
          <button type="button" className="btn btn-primary" onClick={discover} disabled={discovering}>
            {discovering ? <span className="spinner spinner-sm" aria-hidden="true" /> : <RefreshIcon size={14} />}
            {discovering ? 'Discovering…' : 'Auto-discover from this PC'}
          </button>
          <button
            type="button"
            className="btn btn-ghost"
            onClick={() => setPresetOpen((v) => !v)}
            aria-expanded={presetOpen}
            aria-controls="preset-panel"
          >
            <PlusIcon size={14} /> Add preset
            <ChevronDownIcon size={13} className={presetOpen ? 'flip' : undefined} />
          </button>
        </div>
      </section>

      {presetOpen ? (
        <section className="card card-pad preset-panel" id="preset-panel">
          <div className="card-head-row">
            <div>
              <h3 className="card-title">Add preset</h3>
              <p className="card-desc">
                Presets create project-scoped folders inside this workspace. Use <strong>Auto-discover from this PC</strong>{' '}
                for home-directory harnesses.
              </p>
            </div>
            <button type="button" className="btn btn-sm btn-ghost" onClick={() => setPresetOpen(false)}>
              Close
            </button>
          </div>
          <div className="preset-grid">
            {PRESETS.map((preset) => (
              <button
                key={preset.id}
                type="button"
                className="preset-card"
                onClick={() => addPreset(preset)}
                disabled={busyKey !== null}
              >
                <span className="preset-card-top">
                  <span className="preset-card-label">{preset.label}</span>
                  <span className={`tag tag-kind ${targetKindTone(preset.kind)}`}>{prettyKind(preset.kind)}</span>
                  {preset.cloud ? (
                    <span className="cloud-badge" title="Cloud export target">
                      <CloudIcon size={11} />
                    </span>
                  ) : null}
                </span>
                <span className="preset-card-note">{preset.note}</span>
                <span className="preset-card-dir mono">{preset.skills_dir}</span>
                {busyKey === `preset:${preset.id}` ? <span className="spinner spinner-sm" aria-hidden="true" /> : null}
              </button>
            ))}
          </div>
        </section>
      ) : null}

      {sharedDirectories.length > 0 ? (
        <section className="shared-panel" role="note">
          <div className="shared-panel-head">
            <span className="shared-panel-icon" aria-hidden="true">
              <WarningIcon size={16} />
            </span>
            <div>
              <h3 className="shared-panel-title">
                {sharedDirectories.length} shared director{sharedDirectories.length === 1 ? 'y' : 'ies'} detected
              </h3>
              <p className="shared-panel-sub">
                These targets point to the same physical folder through a directory link — editing or removing a skill in
                one affects the other.
              </p>
            </div>
          </div>
          <ul className="shared-list">
            {sharedDirectories.map((group, index) => (
              <li key={`${group.canonical}-${index}`} className="shared-item">
                <div className="shared-item-top">
                  <span className="shared-names">
                    {joinLabels(group.targets).map((name, i) => (
                      <span key={`${name}-${i}`} className="shared-name-chip">
                        {name}
                      </span>
                    ))}
                  </span>
                  <span className="shared-join">share one folder</span>
                </div>
                <code className="shared-path mono">{group.canonical}</code>
                {group.note ? <p className="shared-item-note">{group.note}</p> : null}
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {targets.length === 0 ? (
        <section className="card">
          <div className="empty-state">
            <div className="empty-icon" aria-hidden="true">
              <GridIcon size={22} />
            </div>
            <h3 className="empty-title">No targets configured</h3>
            <p className="empty-hint">
              Auto-discover conventional harness folders on this computer, add a project-scoped preset, or define a custom
              target below.
            </p>
            <button type="button" className="btn btn-primary" onClick={discover} disabled={discovering}>
              <RefreshIcon size={14} /> Auto-discover from this PC
            </button>
          </div>
        </section>
      ) : (
        <div className="target-grid">
          {targets.map(({ spec, info, path }) => {
            const hasInfo = Boolean(info);
            const budget = info && info.token_budget_est > 0 ? info.token_budget_est : 32000;
            const used = info?.est_tokens_total ?? 0;
            const ratio = hasInfo ? Math.min(1, Math.max(0, used / budget)) : 0;
            const pct = hasInfo ? Math.round((used / budget) * 100) : 0;
            const barTone = ratio > 0.9 ? 'is-high' : ratio > 0.6 ? 'is-mid' : '';
            const sharedWith = info?.shared_directories_with ?? [];
            return (
              <article key={spec.id} className="card target-card">
                <header className="target-card-head">
                  <div className="target-card-title-row">
                    <h3 className="target-card-title">{spec.label}</h3>
                    <span className={`tag tag-kind ${targetKindTone(spec.kind)}`}>{prettyKind(spec.kind)}</span>
                    {spec.cloud ? (
                      <span className="cloud-badge cloud-badge-text" title="Cloud export target — status is exported, unverified">
                        <CloudIcon size={11} /> cloud export
                      </span>
                    ) : null}
                  </div>
                  <button
                    type="button"
                    className="btn btn-sm btn-ghost btn-danger-text"
                    onClick={() => setDeleteTarget({ spec, info, path })}
                    title="Remove target from Organon list (never deletes skill files)"
                  >
                    <TrashIcon size={13} /> Remove from list
                  </button>
                </header>

                <div className="target-path-row">
                  <FolderIcon size={13} />
                  <code className="target-path mono">{path}</code>
                  {path && path !== '—' ? (
                    <button
                      type="button"
                      className="btn btn-icon btn-ghost btn-xs"
                      onClick={() => onCopy(path, 'Path copied')}
                      title="Copy folder path"
                      aria-label={`Copy path for ${spec.label}`}
                    >
                      <CopyIcon size={12} />
                    </button>
                  ) : null}
                </div>

                {hasInfo && info ? (
                  <>
                    <div className="target-stats-row">
                      <span className="target-stat">
                        <strong>{info.mounted_count ?? info.skills?.length ?? 0}</strong> mounted
                      </span>
                      <span className="target-stat">
                        <strong>~{formatTokens(used)}</strong> tok est.
                      </span>
                      <span className="target-stat" title="Token load is compared with an estimated context budget">
                        <strong>{pct}%</strong> of est. budget
                      </span>
                    </div>
                    <div className="budget-block" title="Heuristic: SKILL.md bytes / 4 — not a model tokenizer">
                      <div className="budget-bar" role="img" aria-label={`Estimated context load ${pct}%`}>
                        <span className={`budget-fill ${barTone}`} style={{ width: `${Math.max(hasInfo && used > 0 ? 3 : 0, ratio * 100)}%` }} />
                      </div>
                      <div className="budget-caption">
                        ~{used.toLocaleString('en-US')} / {budget.toLocaleString('en-US')} tok estimated context load
                      </div>
                    </div>
                    {(info.skills?.length ?? 0) > 0 ? (
                      <div className="target-skills">
                        {(info.skills ?? []).map((entry) => (
                          <span
                            key={entry.name}
                            className={`target-skill-chip mono ${entry.broken_link ? 'is-broken' : ''}`}
                            title={
                              entry.broken_link
                                ? 'Broken link — target missing'
                                : `${entry.entry_kind ?? 'copy'}${entry.source_path ? ` from ${entry.source_path}` : ''}`
                            }
                          >
                            {entry.broken_link ? '! ' : ''}
                            {entry.name}
                          </span>
                        ))}
                      </div>
                    ) : (
                      <p className="muted-line">No skills mounted on this target yet.</p>
                    )}
                    {sharedWith.length > 0 ? (
                      <div className="target-shared-note">
                        <WarningIcon size={13} /> Shares folder with {joinLabels(sharedWith).join(', ')}
                      </div>
                    ) : null}
                  </>
                ) : (
                  <p className="muted-line">No matrix data for this target yet — run Rescan.</p>
                )}
              </article>
            );
          })}
        </div>
      )}

      <section className="card card-pad custom-target-card">
        <div className="card-head-row">
          <div>
            <h3 className="card-title">Add a custom target</h3>
            <p className="card-desc">
              Target folders must live inside allowed roots — the workspace, the library, or your home folder.
            </p>
          </div>
        </div>
        <form
          className="custom-target-form"
          onSubmit={(event) => {
            event.preventDefault();
            void submitCustom();
          }}
        >
          <div className="form-grid form-grid-3">
            <div className="field">
              <label className="field-label" htmlFor="target-id">
                Id
              </label>
              <input
                id="target-id"
                className="input mono"
                value={formId}
                onChange={(event) => setFormId(event.target.value)}
                placeholder="team-agents"
                spellCheck={false}
                autoComplete="off"
              />
            </div>
            <div className="field">
              <label className="field-label" htmlFor="target-label">
                Label
              </label>
              <input
                id="target-label"
                className="input"
                value={formLabel}
                onChange={(event) => setFormLabel(event.target.value)}
                placeholder="Team agents"
                autoComplete="off"
              />
            </div>
            <div className="field">
              <label className="field-label" htmlFor="target-kind">
                Kind
              </label>
              <div className="select-wrap">
                <select id="target-kind" className="select" value={formKind} onChange={(event) => setFormKind(event.target.value)}>
                  {TARGET_KINDS.map((kind) => (
                    <option key={kind} value={kind}>
                      {kind}
                    </option>
                  ))}
                </select>
                <ChevronDownIcon size={13} className="select-caret" />
              </div>
            </div>
          </div>
          <div className="form-grid form-grid-dir">
            <div className="field">
              <label className="field-label" htmlFor="target-dir">
                Skills directory
              </label>
              <input
                id="target-dir"
                className="input mono"
                value={formDir}
                onChange={(event) => setFormDir(event.target.value)}
                placeholder=".claude/skills (relative to workspace) or an allowed absolute path"
                spellCheck={false}
                autoComplete="off"
              />
            </div>
            <label className="switch-row switch-row-inline">
              <input
                type="checkbox"
                checked={formCloud || CLOUD_KINDS.has(formKind)}
                disabled={CLOUD_KINDS.has(formKind)}
                onChange={(event) => setFormCloud(event.target.checked)}
              />
              <span className={`check-box ${formCloud || CLOUD_KINDS.has(formKind) ? 'is-checked' : ''}`} aria-hidden="true">
                {formCloud || CLOUD_KINDS.has(formKind) ? <CheckIcon size={11} /> : null}
              </span>
              <span className="switch-row-text">
                <strong>Cloud export target</strong>
                <span>Staging mirror only — never marked verified.</span>
              </span>
            </label>
          </div>
          {formError ? (
            <div className="form-error" role="alert">
              {formError}
            </div>
          ) : null}
          <div className="custom-target-foot">
            <span className="field-hint-line">
              Adding a target only registers the folder — no files are written until you apply a plan.
            </span>
            <button type="submit" className="btn btn-primary" disabled={busyKey === 'custom'}>
              {busyKey === 'custom' ? <span className="spinner spinner-sm" aria-hidden="true" /> : <PlusIcon size={14} />}
              Add target
            </button>
          </div>
        </form>
      </section>

      <ConfirmModal
        open={deleteTarget !== null}
        title="Remove target from Organon?"
        danger
        busy={deleteBusy}
        confirmLabel="Remove target"
        onClose={() => {
          if (!deleteBusy) setDeleteTarget(null);
        }}
        onConfirm={confirmDelete}
        body={
          deleteTarget ? (
            <div className="confirm-text">
              <p>
                <strong>{deleteTarget.spec.label}</strong> will be removed from Organon&apos;s target list and saved
                configuration.
              </p>
              <p className="confirm-emphasis">Removes target from Organon list only — never deletes skill files.</p>
              <code className="confirm-path mono">{deleteTarget.path}</code>
            </div>
          ) : null
        }
      />
    </div>
  );
}

import { useEffect, useState } from 'react';
import type {
  Conflict,
  Degradation,
  LibrarySkill,
  MatrixData,
  MatrixRow,
  SkillDetail,
  SkillDetailTarget,
} from '../types';
import { compatibilityLabel, formatTokens, glyphFor, shortHash } from '../format';
import {
  CheckIcon,
  CloseIcon,
  CopyIcon,
  ExportIcon,
  InfoIcon,
  WarningIcon,
} from '../icons';

interface SkillInspectorProps {
  skillName: string | null;
  librarySkill: LibrarySkill | null;
  matrixRow: MatrixRow | null;
  matrix: MatrixData | null;
  detail: SkillDetail | null;
  detailLoading: boolean;
  detailError: string | null;
  onRetryDetail: () => void;
  conflicts: Conflict[];
  onInstallAllLocal: () => void;
  onTurnOffEverywhere: () => void;
  onExportZip: () => void;
  onClose: () => void;
  onCopy: (text: string, label: string) => void;
}

const STATE_LABEL: Record<string, string> = {
  synced: 'Active',
  linked_shared: 'Active · Shared',
  drifted: 'Outdated',
  missing: 'Not installed',
  broken_link: 'Broken link',
  exported_unverified: 'Exported · Unverified',
  not_in_library: 'Not in library',
};

const STATE_CLASS: Record<string, string> = {
  synced: 'state-synced',
  linked_shared: 'state-linked',
  drifted: 'state-drifted',
  missing: 'state-missing',
  broken_link: 'state-broken',
  exported_unverified: 'state-exported',
  not_in_library: 'state-extra',
};

const CLASS_INFO: { key: 'local_harness' | 'cloud_code_execution' | 'chat_only'; label: string; hint: string }[] = [
  { key: 'local_harness', label: 'Local harness', hint: 'Runs directly on this machine with full filesystem access' },
  { key: 'cloud_code_execution', label: 'Cloud code exec', hint: 'Sandboxed code interpreter in a cloud app' },
  { key: 'chat_only', label: 'Chat only', hint: 'Instructions only — scripts and tools are not executed' },
];

function DegradationList({ items, defaultOpen, listKey }: { items: Degradation[]; defaultOpen: boolean; listKey: string }) {
  const [open, setOpen] = useState(defaultOpen);
  useEffect(() => {
    setOpen(defaultOpen);
  }, [listKey, defaultOpen]);
  if (items.length === 0) return null;
  return (
    <div className="degradation-box">
      <button type="button" className="degradation-toggle" onClick={() => setOpen((v) => !v)} aria-expanded={open}>
        <span>{open ? 'Hide' : 'Show'} {items.length} degradation{items.length === 1 ? '' : 's'}</span>
        <span className="degradation-caret" aria-hidden="true">
          {open ? '▾' : '▸'}
        </span>
      </button>
      {open ? (
        <ul className="degradation-list">
          {items.map((item, index) => (
            <li key={`${item.item}-${item.reason_code}-${index}`} className="degradation-item" title={item.detail || undefined}>
              <code className="mono">{item.item}</code>
              <span className="degradation-reason">{item.reason_code.replace(/_/g, ' ')}</span>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

function levelPill(level: string | undefined) {
  const value = (level ?? '').toLowerCase();
  if (value === 'full') return 'pill pill-teal';
  if (value === 'partial') return 'pill pill-amber';
  if (value === 'none' || value === 'unsupported') return 'pill pill-red';
  return 'pill pill-muted';
}

export function SkillInspector({
  skillName,
  librarySkill,
  matrixRow,
  matrix,
  detail,
  detailLoading,
  detailError,
  onRetryDetail,
  conflicts,
  onInstallAllLocal,
  onTurnOffEverywhere,
  onExportZip,
  onClose,
  onCopy,
}: SkillInspectorProps) {
  const effectiveName = detail?.name ?? skillName;
  const treeHash = detail?.tree_sha256 ?? librarySkill?.tree_sha256 ?? '';
  const estTokens = detail?.est_tokens ?? librarySkill?.est_tokens ?? 0;
  const filesCount = detail?.files_count ?? librarySkill?.files_count ?? 0;
  const audit = detail?.audit ?? librarySkill?.audit ?? null;
  const description = detail?.description ?? librarySkill?.description ?? '';

  const targetsView: SkillDetailTarget[] =
    detail?.targets ??
    (matrix && skillName
      ? matrix.targets.map((target) => {
          const cell = matrixRow?.per_target[target.id];
          const status = cell?.status ?? 'missing';
          return {
            id: target.id,
            label: `${target.label}${target.cloud ? ' ☁' : ''}`,
            status,
            state_label: STATE_LABEL[status] ?? status,
            entry_kind: cell?.entry_kind,
            source_path: cell?.detail,
          };
        })
      : []);

  const skillConflicts = conflicts.filter((c) => skillName && c.skills?.includes(skillName));
  const findings = audit?.findings ?? [];
  const compatibility = detail?.compatibility ?? null;
  const degradations = compatibility?.degradations ?? [];
  const capabilities = detail?.capabilities ?? null;

  if (!effectiveName) {
    return (
      <aside className="inspector" aria-label="Skill inspector">
        <div className="inspector-empty">
          <div className="empty-icon" aria-hidden="true">
            <InfoIcon size={20} />
          </div>
          <h3 className="empty-title">No skill selected</h3>
          <p className="empty-hint">Pick a skill name in the matrix to inspect its files, targets and compatibility.</p>
        </div>
      </aside>
    );
  }

  const auditTone = audit?.status === 'warn' ? 'pill-amber' : audit?.status === 'error' ? 'pill-red' : 'pill-teal';
  const auditText =
    audit?.status === 'warn'
      ? `Static audit · ${audit.warnings} warning${audit.warnings === 1 ? '' : 's'}`
      : audit?.status === 'error'
        ? `Static audit · ${audit.errors} error${audit.errors === 1 ? '' : 's'}`
        : 'Static audit ok';

  return (
    <aside className="inspector" aria-label="Skill inspector">
      <div className="inspector-scroll">
        <div className="inspector-top">
          <span className="eyebrow">Inspector</span>
          <button type="button" className="btn btn-icon btn-ghost" onClick={onClose} aria-label="Close inspector">
            <CloseIcon size={14} />
          </button>
        </div>

        <div className="inspector-title-row">
          <h2 className="inspector-title mono">{effectiveName}</h2>
        </div>
        <div className="inspector-badges">
          <span className={`pill ${auditTone}`} title="Deterministic static checks only">
            {auditText}
          </span>
          {!librarySkill && matrixRow && !matrixRow.in_library ? (
            <span className="pill pill-muted">not in library</span>
          ) : null}
          {detailLoading ? (
            <span className="pill pill-muted">
              <span className="spinner spinner-xs" aria-hidden="true" /> loading detail…
            </span>
          ) : null}
        </div>
        {description ? <p className="inspector-desc">{description}</p> : null}

        {detailError ? (
          <div className="inline-error" role="alert">
            <WarningIcon size={14} />
            <div className="inline-error-text">
              <strong>Could not load full detail.</strong> {detailError}
            </div>
            <button type="button" className="btn btn-sm btn-ghost" onClick={onRetryDetail}>
              Retry
            </button>
          </div>
        ) : null}

        <section className="inspector-section" aria-label="Context cost">
          <div className="cost-card">
            <div className="cost-main">
              <span className="cost-value">~{formatTokens(estTokens)}</span>
              <span className="cost-unit">tokens context cost</span>
            </div>
            <div className="cost-caption">Estimated as SKILL.md bytes / 4 (heuristic)</div>
          </div>
          <div className="mini-grid">
            <div className="mini-stat">
              <span className="mini-label">Files</span>
              <span className="mini-value">{filesCount}</span>
            </div>
            <div className="mini-stat">
              <span className="mini-label">Tree hash</span>
              <button
                type="button"
                className="hash-btn mono"
                title={treeHash ? `${treeHash} — click to copy` : 'No hash yet'}
                onClick={() => treeHash && onCopy(treeHash, 'Tree hash copied')}
                disabled={!treeHash}
              >
                sha {shortHash(treeHash)}
                <CopyIcon size={11} />
              </button>
            </div>
          </div>
        </section>

        <section className="inspector-section">
          <h3 className="section-title">
            Targets <span className="section-count">{targetsView.length}</span>
          </h3>
          <ul className="target-state-list">
            {targetsView.map((target) => {
              const cell = matrixRow?.per_target[target.id];
              const fallbackGlyph = glyphFor(cell);
              return (
                <li key={target.id} className="target-state-row">
                  <div className="target-state-top">
                    <span className="target-state-name">{target.label}</span>
                    <span className={`state-pill ${STATE_CLASS[target.status] ?? 'state-muted'}`}>
                      <span aria-hidden="true">{fallbackGlyph}</span> {target.state_label || STATE_LABEL[target.status] || target.status}
                    </span>
                  </div>
                  <div className="target-state-meta">
                    {target.entry_kind ? <span className="entry-tag">{target.entry_kind}</span> : null}
                    {target.source_label || target.source_path ? (
                      <span className="target-source mono" title={target.source_path}>
                        {target.source_label || target.source_path}
                      </span>
                    ) : null}
                  </div>
                </li>
              );
            })}
            {targetsView.length === 0 ? <li className="muted-line">No targets configured.</li> : null}
          </ul>
        </section>

        <section className="inspector-section">
          <h3 className="section-title">Compatibility</h3>
          {compatibility ? (
            <div className="compat-list">
              {CLASS_INFO.map((info) => {
                const level = compatibility[info.key];
                const classDegradations = degradations.filter((d) => d.target_class === info.key);
                return (
                  <div key={info.key} className="compat-row-wrap" title={info.hint}>
                    <div className="compat-row">
                      <span className="compat-label">{info.label}</span>
                      <span className={levelPill(level)}>{compatibilityLabel(level)}</span>
                    </div>
                    {classDegradations.length > 0 ? (
                      <DegradationList
                        items={classDegradations}
                        defaultOpen={info.key !== 'local_harness'}
                        listKey={`${effectiveName}-${info.key}`}
                      />
                    ) : null}
                  </div>
                );
              })}
              {degradations.some((d) => !CLASS_INFO.some((c) => c.key === d.target_class)) ? (
                <DegradationList
                  items={degradations.filter((d) => !CLASS_INFO.some((c) => c.key === d.target_class))}
                  defaultOpen
                  listKey={`${effectiveName}-other`}
                />
              ) : null}
            </div>
          ) : detailLoading || detailError ? (
            <div className="compat-list">
              {[0, 1, 2].map((i) => (
                <div key={i} className="compat-row">
                  <span className="skeleton skeleton-line" style={{ width: 110 }} />
                  <span className="skeleton skeleton-pill" />
                </div>
              ))}
            </div>
          ) : (
            <p className="muted-line">Compatibility appears once the skill detail loads.</p>
          )}
          {capabilities ? (
            <div className="cap-chips">
              <span className={`cap-chip ${capabilities.has_scripts ? 'cap-on' : ''}`} title={(capabilities.scripts ?? []).join('\n') || 'No scripts'}>
                {capabilities.scripts?.length ?? 0} script{capabilities.scripts?.length === 1 ? '' : 's'}
              </span>
              <span
                className={`cap-chip ${capabilities.has_references ? 'cap-on' : ''}`}
                title={(capabilities.reference_files ?? []).join('\n') || 'No reference files'}
              >
                {capabilities.reference_files?.length ?? 0} reference{capabilities.reference_files?.length === 1 ? '' : 's'}
              </span>
              {capabilities.has_local_paths ? (
                <span className="cap-chip cap-warn" title="Instructions mention local absolute paths">
                  local paths
                </span>
              ) : null}
            </div>
          ) : null}
          <p className="compat-note">
            {detail?.compatibility_note ?? 'Static capability check — not a model performance claim.'}
          </p>
        </section>

        <section className="inspector-section">
          <h3 className="section-title">Static quality</h3>
          {skillConflicts.length > 0 ? (
            <ul className="quality-list">
              {skillConflicts.map((conflict, index) => (
                <li key={`${conflict.type}-${index}`} className="quality-item quality-amber">
                  <div className="quality-top">
                    <span className="quality-type">{conflict.type.replace(/_/g, ' ')}</span>
                    <span className="tag tag-amber">heuristic</span>
                  </div>
                  <div className="quality-detail">{conflict.detail}</div>
                  <div className="quality-skills">
                    {(conflict.skills ?? []).map((name) => (
                      <code key={name} className="mono chip-code">
                        {name}
                      </code>
                    ))}
                  </div>
                </li>
              ))}
            </ul>
          ) : null}
          {findings.length > 0 ? (
            <ul className="quality-list">
              {findings.map((finding, index) => (
                <li
                  key={`${finding.code}-${index}`}
                  className={`quality-item ${finding.level === 'error' ? 'quality-red' : 'quality-amber'}`}
                >
                  <div className="quality-top">
                    <span className="quality-type">{finding.code}</span>
                    <span className={`tag ${finding.level === 'error' ? 'tag-red' : 'tag-amber'}`}>{finding.level}</span>
                  </div>
                  <div className="quality-detail">{finding.message}</div>
                </li>
              ))}
            </ul>
          ) : null}
          {skillConflicts.length === 0 && findings.length === 0 ? (
            <p className="muted-line">No static quality flags for this skill.</p>
          ) : null}
        </section>

        <section className="inspector-actions" aria-label="Quick actions">
          <button type="button" className="btn btn-soft-teal btn-block" onClick={onInstallAllLocal}>
            <CheckIcon size={14} /> Install on all local harnesses
          </button>
          <button type="button" className="btn btn-ghost btn-block" onClick={onTurnOffEverywhere}>
            <CloseIcon size={14} /> Turn off everywhere
          </button>
          <button type="button" className="btn btn-ghost btn-block" onClick={onExportZip}>
            <ExportIcon size={14} /> Export skill ZIP
          </button>
          <p className="inspector-foot-hint">
            Quick actions only stage changes. Nothing touches disk until you review the plan and apply.
          </p>
        </section>
      </div>
    </aside>
  );
}

import { useEffect, useMemo, useState } from 'react';
import { apiCall, errorMessage } from '../api';
import type {
  AppState,
  ExportDegradation,
  ExportRequest,
  ExportResult,
  GitPublishRequest,
  GitPublishResult,
  LibrarySkill,
  PushToast,
} from '../types';
import { composeCommitMessage, formatBytes, isValidKebab, shortHash } from '../format';
import {
  ArrowRightIcon,
  CheckIcon,
  CloudIcon,
  CopyIcon,
  FileArchiveIcon,
  FileTextIcon,
  GitBranchIcon,
  InfoIcon,
  PackageIcon,
  WarningIcon,
} from '../icons';

interface ExportPageProps {
  state: AppState;
  library: LibrarySkill[];
  prefillSkills: string[] | null;
  prefillNonce: number;
  onCopy: (text: string, label: string) => void;
  pushToast: PushToast;
}

interface ExportResultState {
  request: ExportRequest;
  result: ExportResult;
}

const OFFICIAL_LINKS = ['https://claude.ai/plugins', 'https://chatgpt.com/plugins'];

function degradationLabel(item: ExportDegradation, index: number): string {
  return item.reason_code ? item.reason_code.replace(/_/g, ' ') : `item ${index + 1}`;
}

function DegradationRows({
  items,
  showSkill = true,
}: {
  items: ExportDegradation[];
  showSkill?: boolean;
}) {
  return (
    <ul className="degradation-rows">
      {items.map((item, index) => (
        <li key={`${item.skill ?? 'skill'}-${item.item}-${index}`} className="degradation-row">
          <div className="degradation-row-top">
            {showSkill && item.skill ? <code className="mono degradation-skill">{item.skill}</code> : null}
            <code className="mono degradation-item">{item.item}</code>
            <span className="degradation-code">{degradationLabel(item, index)}</span>
            {item.target_class ? <span className="tag tag-amber">{item.target_class.replace(/_/g, ' ')}</span> : null}
          </div>
          {item.detail ? <div className="degradation-detail">{item.detail}</div> : null}
        </li>
      ))}
    </ul>
  );
}

function OfficialLinks({ onCopy }: { onCopy: (text: string, label: string) => void }) {
  return (
    <div className="official-links">
      <div className="official-links-title">Official import pages</div>
      {OFFICIAL_LINKS.map((url) => (
        <div key={url} className="official-link-row">
          <code className="mono official-url">{url}</code>
          <button type="button" className="link-btn" onClick={() => onCopy(url, 'Link copied')}>
            <CopyIcon size={12} /> Copy link
          </button>
        </div>
      ))}
    </div>
  );
}

function ResultPanel({
  exportResult,
  gitResult,
  ack,
  onAckChange,
  onConfirmPartial,
  busy,
  onCopy,
}: {
  exportResult: ExportResultState | null;
  gitResult: GitPublishResult | null;
  ack: boolean;
  onAckChange: (value: boolean) => void;
  onConfirmPartial: () => void;
  busy: string | null;
  onCopy: (text: string, label: string) => void;
}) {
  const hasResult = Boolean(exportResult || gitResult);

  return (
    <aside className="result-panel card" aria-label="Export result">
      <header className="result-head">
        <div>
          <div className="eyebrow">Output</div>
          <h2 className="card-title">{gitResult ? 'Git publish result' : 'Export result'}</h2>
        </div>
        {exportResult && !exportResult.result.needs_confirmation ? (
          <span className="pill pill-teal">
            <CheckIcon size={12} /> Written
          </span>
        ) : null}
        {exportResult?.result.needs_confirmation ? (
          <span className="pill pill-amber">
            <WarningIcon size={12} /> Needs confirmation
          </span>
        ) : null}
        {gitResult ? <span className="pill pill-blue">Git</span> : null}
      </header>

      {!hasResult ? (
        <div className="result-empty">
          <div className="empty-icon" aria-hidden="true">
            <PackageIcon size={22} />
          </div>
          <h3 className="empty-title">Nothing exported yet</h3>
          <p className="empty-hint">
            Choose a format on the left and press its export button. Every artefact is written to disk and listed
            here with its size and SHA-256 — nothing leaves this machine unless you opt into a git push.
          </p>
        </div>
      ) : null}

      {exportResult ? (
        <div className="result-body">
          {exportResult.result.needs_confirmation ? (
            <div className="ack-panel" role="alert">
              <div className="ack-head">
                <WarningIcon size={16} />
                <div>
                  <strong>Partial export needs confirmation</strong>
                  <p>
                    Some selected skills contain scripts or files that cannot work for this target class. Nothing
                    has been written yet.
                  </p>
                </div>
              </div>
              <DegradationRows items={exportResult.result.degradations ?? []} />
              <label className={`ack-check ${ack ? 'is-checked' : ''}`}>
                <input type="checkbox" checked={ack} onChange={(event) => onAckChange(event.target.checked)} />
                <span className="check-box" aria-hidden="true">
                  {ack ? <CheckIcon size={11} /> : null}
                </span>
                <span>
                  I understand {exportResult.result.degradations?.length ?? 0} feature
                  {(exportResult.result.degradations?.length ?? 0) === 1 ? '' : 's'}/script
                  {(exportResult.result.degradations?.length ?? 0) === 1 ? ' is' : 's are'} omitted for this target
                </span>
              </label>
              <button
                type="button"
                className="btn btn-amber-solid btn-block"
                onClick={onConfirmPartial}
                disabled={!ack || busy !== null}
              >
                {busy === 'confirm' ? <span className="spinner spinner-sm" aria-hidden="true" /> : null}
                Export partial bundle (acknowledged)
              </button>
            </div>
          ) : (
            <>
              <div className="result-summary-row">
                <span className="tag tag-teal">{exportResult.result.format ?? exportResult.request.format}</span>
                <span className="result-count">
                  {exportResult.result.files?.length ?? 0} file{(exportResult.result.files?.length ?? 0) === 1 ? '' : 's'}
                </span>
              </div>

              {(exportResult.result.files?.length ?? 0) > 0 ? (
                <ul className="file-list">
                  {(exportResult.result.files ?? []).map((file, index) => (
                    <li key={`${file.name}-${index}`} className="file-row">
                      <div className="file-row-top">
                        <span className="file-name mono">{file.name}</span>
                        <span className="file-size">{formatBytes(file.size_bytes)}</span>
                      </div>
                      {file.sha256 ? (
                        <button
                          type="button"
                          className="hash-btn mono"
                          title={`${file.sha256} — click to copy full SHA-256`}
                          onClick={() => onCopy(file.sha256 ?? '', 'SHA-256 copied')}
                        >
                          sha {shortHash(file.sha256, 16)}
                          <CopyIcon size={11} />
                        </button>
                      ) : null}
                      {file.path ? <div className="file-path mono">{file.path}</div> : null}
                    </li>
                  ))}
                </ul>
              ) : null}

              {exportResult.result.directory ? (
                <div className="result-directory">
                  <span className="result-directory-label">Folder</span>
                  <code className="mono">{exportResult.result.directory}</code>
                </div>
              ) : null}

              {(exportResult.result.degradations?.length ?? 0) > 0 && !exportResult.result.needs_confirmation ? (
                <div className="result-degradations">
                  <div className="result-degradations-title">
                    <InfoIcon size={13} /> Omitted from this bundle (acknowledged)
                  </div>
                  <DegradationRows items={exportResult.result.degradations ?? []} />
                </div>
              ) : null}

              {exportResult.result.import_instructions ? (
                <div className="import-card">
                  <div className="import-card-title">How to import</div>
                  <pre className="import-instructions">{exportResult.result.import_instructions}</pre>
                </div>
              ) : null}

              <OfficialLinks onCopy={onCopy} />
            </>
          )}
        </div>
      ) : null}

      {gitResult ? (
        <div className="result-body">
          <div className="git-badges">
            <span className={`pill ${gitResult.committed ? 'pill-teal' : 'pill-muted'}`}>
              {gitResult.committed ? 'Committed' : 'Not committed'}
            </span>
            <span className={`pill ${gitResult.pushed ? 'pill-blue' : 'pill-muted'}`}>
              {gitResult.pushed ? 'Pushed' : 'Not pushed'}
            </span>
            {gitResult.status === 'nothing_to_commit' ? <span className="pill pill-amber">Nothing to commit</span> : null}
          </div>
          {gitResult.repo_dir_label ? (
            <div className="result-directory">
              <span className="result-directory-label">Repository</span>
              <code className="mono">{gitResult.repo_dir_label}</code>
            </div>
          ) : null}
          {gitResult.commit_sha ? (
            <button
              type="button"
              className="hash-btn mono"
              title={`${gitResult.commit_sha} — click to copy commit SHA`}
              onClick={() => onCopy(gitResult.commit_sha ?? '', 'Commit SHA copied')}
            >
              HEAD {shortHash(gitResult.commit_sha, 12)}
              <CopyIcon size={11} />
            </button>
          ) : null}
          {gitResult.message ? <p className="result-note">{gitResult.message}</p> : null}
          {(gitResult.written?.length ?? 0) > 0 ? (
            <div className="written-block">
              <div className="written-title">Written paths ({gitResult.written?.length})</div>
              <ul className="written-list">
                {(gitResult.written ?? []).map((path) => (
                  <li key={path} className="mono">
                    {path}
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
          {gitResult.import_instructions ? (
            <div className="import-card">
              <div className="import-card-title">How to import</div>
              <pre className="import-instructions">{gitResult.import_instructions}</pre>
            </div>
          ) : null}
          <OfficialLinks onCopy={onCopy} />
        </div>
      ) : null}
    </aside>
  );
}

export function ExportPage({ state, library, prefillSkills, prefillNonce, onCopy, pushToast }: ExportPageProps) {
  const skills = library ?? [];
  const libraryNames = useMemo(() => skills.map((skill) => skill.name), [skills]);

  const [selected, setSelected] = useState<Set<string>>(() => new Set(libraryNames));
  const [outDir, setOutDir] = useState('');
  const [pluginName, setPluginName] = useState('research-bundle');
  const [displayName, setDisplayName] = useState('Research Bundle');
  const [version, setVersion] = useState('0.1.0');
  const [marketplaceFormat, setMarketplaceFormat] = useState<'claude' | 'codex'>('claude');
  const [markdownName, setMarkdownName] = useState('organon-skills');
  const [budgetBytes, setBudgetBytes] = useState('65536');
  const [repoDir, setRepoDir] = useState('');
  const [subdir, setSubdir] = useState('');
  const [commitChanges, setCommitChanges] = useState(true);
  const [pushRemote, setPushRemote] = useState(false);
  const [allowDirty, setAllowDirty] = useState(false);
  const [commitMessage, setCommitMessage] = useState('');
  const [busy, setBusy] = useState<string | null>(null);
  const [exportResult, setExportResult] = useState<ExportResultState | null>(null);
  const [gitResult, setGitResult] = useState<GitPublishResult | null>(null);
  const [ack, setAck] = useState(false);

  // Re-apply a prefill coming from the inspector or command palette.
  useEffect(() => {
    if (prefillNonce === 0) return;
    if (prefillSkills && prefillSkills.length > 0) {
      const allowed = new Set(libraryNames);
      const next = prefillSkills.filter((name) => allowed.has(name));
      setSelected(new Set(next.length > 0 ? next : libraryNames));
    }
  }, [prefillNonce, prefillSkills, libraryNames]);

  // Keep selection consistent when the library changes.
  useEffect(() => {
    setSelected((prev) => {
      const allowed = new Set(libraryNames);
      const next = new Set<string>();
      for (const name of prev) if (allowed.has(name)) next.add(name);
      if (prev.size === 0 && libraryNames.length > 0) {
        // First load: default to everything selected.
        for (const name of libraryNames) next.add(name);
      }
      return next;
    });
  }, [libraryNames]);

  const selectedNames = useMemo(
    () => libraryNames.filter((name) => selected.has(name)),
    [libraryNames, selected],
  );

  const toggleSkill = (name: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });
  };

  const pluginValid = isValidKebab(pluginName.trim());
  const versionValid = /^\d+\.\d+\.\d+$/.test(version.trim());
  const budgetValue = Number(budgetBytes);

  const validateBundle = (): string | null => {
    if (selectedNames.length === 0) return 'Select at least one skill to export.';
    if (!pluginValid) return 'Bundle name must be kebab-case, for example "research-bundle".';
    if (!versionValid) return 'Version must be semantic, for example 0.1.0.';
    return null;
  };

  const runExport = async (request: ExportRequest) => {
    const key = request.allow_partial ? 'confirm' : request.format;
    setBusy(key);
    try {
      const res = await apiCall<ExportResult>('POST', '/api/export', request);
      setGitResult(null);
      setExportResult({ request, result: res });
      setAck(false);
      if (res.needs_confirmation) {
        pushToast({
          kind: 'warning',
          title: 'Partial export needs your confirmation',
          message: `${res.degradations?.length ?? 0} item(s) cannot run on this target class. Nothing was written.`,
        });
      } else {
        pushToast({
          kind: 'success',
          title: 'Export complete',
          message: `${res.files?.length ?? 0} file(s) written`,
        });
      }
    } catch (err) {
      pushToast({ kind: 'error', title: 'Export failed', message: errorMessage(err) });
    } finally {
      setBusy(null);
    }
  };

  const handleSkillZips = () => {
    if (selectedNames.length === 0) {
      pushToast({ kind: 'warning', title: 'Nothing selected', message: 'Select at least one skill to export.' });
      return;
    }
    void runExport({
      format: 'skill_zip',
      skills: selectedNames,
      out_dir: outDir.trim() || undefined,
    });
  };

  const handlePluginZip = () => {
    const problem = validateBundle();
    if (problem) {
      pushToast({ kind: 'warning', title: 'Check the bundle settings', message: problem });
      return;
    }
    void runExport({
      format: 'plugin_zip',
      plugin_name: pluginName.trim(),
      display_name: displayName.trim() || pluginName.trim(),
      version: version.trim(),
      skills: selectedNames,
      out_dir: outDir.trim() || undefined,
    });
  };

  const handleMarketplace = () => {
    const problem = validateBundle();
    if (problem) {
      pushToast({ kind: 'warning', title: 'Check the bundle settings', message: problem });
      return;
    }
    void runExport({
      format: 'marketplace',
      plugin_name: pluginName.trim(),
      display_name: displayName.trim() || pluginName.trim(),
      version: version.trim(),
      marketplace_format: marketplaceFormat,
      skills: selectedNames,
      out_dir: outDir.trim() || undefined,
    });
  };

  const handleMarkdown = () => {
    if (selectedNames.length === 0) {
      pushToast({ kind: 'warning', title: 'Nothing selected', message: 'Select at least one skill to export.' });
      return;
    }
    if (!Number.isFinite(budgetValue) || budgetValue < 1024) {
      pushToast({ kind: 'warning', title: 'Check the byte budget', message: 'Budget must be a number of at least 1024 bytes.' });
      return;
    }
    void runExport({
      format: 'markdown',
      plugin_name: markdownName.trim() || 'organon-skills',
      skills: selectedNames,
      budget_bytes: Math.round(budgetValue),
      out_dir: outDir.trim() || undefined,
    });
  };

  const handleGitPublish = async () => {
    if (selectedNames.length === 0) {
      pushToast({ kind: 'warning', title: 'Nothing selected', message: 'Select at least one skill to publish.' });
      return;
    }
    if (!repoDir.trim()) {
      pushToast({ kind: 'warning', title: 'Repository folder required', message: 'Enter the path of a local git repository inside allowed roots.' });
      return;
    }
    if (!pluginValid) {
      pushToast({ kind: 'warning', title: 'Check the bundle name', message: 'Bundle name must be kebab-case, for example "research-bundle".' });
      return;
    }
    const request: GitPublishRequest = {
      repo_dir: repoDir.trim(),
      format: marketplaceFormat,
      plugin_name: pluginName.trim(),
      display_name: displayName.trim() || pluginName.trim(),
      version: version.trim(),
      skills: selectedNames,
      commit: commitChanges,
      push: pushRemote,
      commit_message: commitMessage.trim() || composeCommitMessage(pluginName.trim(), selectedNames.length),
      allow_dirty: allowDirty,
    };
    if (subdir.trim()) request.subdir = subdir.trim();
    setBusy('git');
    try {
      const res = await apiCall<GitPublishResult>('POST', '/api/export/github', request);
      setExportResult(null);
      setGitResult(res);
      pushToast({
        kind: 'success',
        title: res.pushed ? 'Marketplace published and pushed' : res.committed ? 'Marketplace committed' : 'Marketplace written',
        message: res.commit_sha ? `HEAD ${shortHash(res.commit_sha, 10)}` : res.status === 'nothing_to_commit' ? 'Nothing to commit — files already up to date.' : undefined,
      });
    } catch (err) {
      pushToast({ kind: 'error', title: 'Git publish failed', message: errorMessage(err) });
    } finally {
      setBusy(null);
    }
  };

  const confirmPartial = () => {
    if (!exportResult) return;
    void runExport({ ...exportResult.request, allow_partial: true });
  };

  const selectAll = () => setSelected(new Set(libraryNames));
  const clearAll = () => setSelected(new Set());

  return (
    <div className="page-body export-page">
      <div className="export-layout">
        <div className="export-main">
          <section className="card card-pad">
            <div className="card-head-row">
              <div>
                <h2 className="card-title">Skills to export</h2>
                <p className="card-desc">The same selection feeds every bundle format below.</p>
              </div>
              <div className="chips-actions">
                <span className="pill pill-muted">
                  {selectedNames.length} of {libraryNames.length} selected
                </span>
                <button type="button" className="link-btn" onClick={selectAll}>
                  All
                </button>
                <button type="button" className="link-btn" onClick={clearAll}>
                  Clear
                </button>
              </div>
            </div>
            <div className="check-chip-grid">
              {skills.map((skill) => {
                const checked = selected.has(skill.name);
                return (
                  <button
                    key={skill.name}
                    type="button"
                    className={`check-chip ${checked ? 'is-checked' : ''}`}
                    onClick={() => toggleSkill(skill.name)}
                    aria-pressed={checked}
                    title={skill.description}
                  >
                    <span className={`check-box ${checked ? 'is-checked' : ''}`} aria-hidden="true">
                      {checked ? <CheckIcon size={11} /> : null}
                    </span>
                    <span className="mono">{skill.name}</span>
                    <span className="check-chip-meta">~{skill.est_tokens} tok</span>
                  </button>
                );
              })}
              {skills.length === 0 ? <p className="muted-line">No library skills available to export.</p> : null}
            </div>
            {state.collections.length > 0 ? (
              <div className="quick-select-row">
                <span className="toolbar-label">Collections</span>
                {state.collections.map((collection) => (
                  <button
                    key={collection.name}
                    type="button"
                    className="mini-chip"
                    onClick={() => setSelected(new Set(collection.skills.filter((name) => libraryNames.includes(name))))}
                  >
                    {collection.name} ({collection.skills.length})
                  </button>
                ))}
              </div>
            ) : null}
            <div className="field export-outdir">
              <label className="field-label" htmlFor="export-outdir">
                Output folder <span className="field-hint">optional — leave empty for the default exports folder</span>
              </label>
              <input
                id="export-outdir"
                className="input mono"
                placeholder="Default workspace exports folder"
                value={outDir}
                onChange={(event) => setOutDir(event.target.value)}
                spellCheck={false}
                autoComplete="off"
              />
              <p className="field-hint-line">Must resolve inside allowed roots (workspace, library, or your home folder).</p>
            </div>
          </section>

          <div className="export-cards">
            <section className="card export-card">
              <div className="export-card-head">
                <span className="format-icon tone-teal">
                  <FileArchiveIcon size={18} />
                </span>
                <div>
                  <h3 className="export-card-title">Skill ZIP packages</h3>
                  <p className="export-card-desc">
                    One <code className="mono">.zip</code> per skill for Claude.ai and ChatGPT skill upload. The top-level
                    folder inside each archive matches the skill name.
                  </p>
                </div>
              </div>
              <div className="export-card-foot">
                <span className="export-card-note">Cloud skill upload — scripts may need confirmation.</span>
                <button type="button" className="btn btn-primary" onClick={handleSkillZips} disabled={busy !== null || selectedNames.length === 0}>
                  {busy === 'skill_zip' ? <span className="spinner spinner-sm" aria-hidden="true" /> : <FileArchiveIcon size={14} />}
                  Export Skill ZIPs
                </button>
              </div>
            </section>

            <section className="card export-card">
              <div className="export-card-head">
                <span className="format-icon tone-violet">
                  <PackageIcon size={18} />
                </span>
                <div>
                  <h3 className="export-card-title">Claude Plugin bundle (.zip)</h3>
                  <p className="export-card-desc">
                    One multi-skill plugin archive with <code className="mono">.claude-plugin/plugin.json</code> — works
                    for Claude chat, Cowork and Claude Code upload.
                  </p>
                </div>
              </div>
              <div className="form-grid form-grid-3">
                <div className="field">
                  <label className="field-label" htmlFor="plugin-name">
                    Plugin name
                  </label>
                  <input
                    id="plugin-name"
                    className={`input mono ${pluginName && !pluginValid ? 'is-invalid' : ''}`}
                    value={pluginName}
                    onChange={(event) => setPluginName(event.target.value)}
                    placeholder="research-bundle"
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
                <div className="field">
                  <label className="field-label" htmlFor="plugin-display">
                    Display name
                  </label>
                  <input
                    id="plugin-display"
                    className="input"
                    value={displayName}
                    onChange={(event) => setDisplayName(event.target.value)}
                    placeholder="Research Bundle"
                    autoComplete="off"
                  />
                </div>
                <div className="field">
                  <label className="field-label" htmlFor="plugin-version">
                    Version
                  </label>
                  <input
                    id="plugin-version"
                    className={`input mono ${version && !versionValid ? 'is-invalid' : ''}`}
                    value={version}
                    onChange={(event) => setVersion(event.target.value)}
                    placeholder="0.1.0"
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
              </div>
              <div className="export-card-foot">
                <span className="export-card-note">Name is shared with the marketplace and git publish cards.</span>
                <button type="button" className="btn btn-primary" onClick={handlePluginZip} disabled={busy !== null || selectedNames.length === 0}>
                  {busy === 'plugin_zip' ? <span className="spinner spinner-sm" aria-hidden="true" /> : <PackageIcon size={14} />}
                  Build Plugin ZIP
                </button>
              </div>
            </section>

            <section className="card export-card">
              <div className="export-card-head">
                <span className="format-icon tone-blue">
                  <GitBranchIcon size={18} />
                </span>
                <div>
                  <h3 className="export-card-title">GitHub Plugin Marketplace</h3>
                  <p className="export-card-desc">
                    Generates a complete <code className="mono">organon-marketplace</code> folder you can commit to a
                    repository and import through GitHub.
                  </p>
                </div>
              </div>
              <div className="radio-cards" role="radiogroup" aria-label="Marketplace format">
                <button
                  type="button"
                  role="radio"
                  aria-checked={marketplaceFormat === 'claude'}
                  className={`radio-card ${marketplaceFormat === 'claude' ? 'is-checked' : ''}`}
                  onClick={() => setMarketplaceFormat('claude')}
                >
                  <span className="radio-dot" aria-hidden="true" />
                  <span className="radio-card-text">
                    <strong>Claude + OpenAI compatible</strong>
                    <span>One folder works for Claude and OpenAI Workspace GitHub import.</span>
                    <code className="mono">.claude-plugin/marketplace.json</code>
                  </span>
                </button>
                <button
                  type="button"
                  role="radio"
                  aria-checked={marketplaceFormat === 'codex'}
                  className={`radio-card ${marketplaceFormat === 'codex' ? 'is-checked' : ''}`}
                  onClick={() => setMarketplaceFormat('codex')}
                >
                  <span className="radio-dot" aria-hidden="true" />
                  <span className="radio-card-text">
                    <strong>Native Codex</strong>
                    <span>Codex plugin marketplace layout.</span>
                    <code className="mono">.agents/plugins/marketplace.json</code>
                  </span>
                </button>
              </div>
              <div className="export-card-foot">
                <span className="export-card-note">Reuses the plugin name and display name above.</span>
                <button type="button" className="btn btn-primary" onClick={handleMarketplace} disabled={busy !== null || selectedNames.length === 0}>
                  {busy === 'marketplace' ? <span className="spinner spinner-sm" aria-hidden="true" /> : <GitBranchIcon size={14} />}
                  Generate Marketplace folder
                </button>
              </div>
            </section>

            <section className="card export-card">
              <div className="export-card-head">
                <span className="format-icon tone-amber">
                  <FileTextIcon size={18} />
                </span>
                <div>
                  <h3 className="export-card-title">Markdown instructions pack</h3>
                  <p className="export-card-desc">
                    A chat-only <code className="mono">.md</code> bundle trimmed to fit project or custom-instruction
                    budgets. Scripts are omitted and listed explicitly.
                  </p>
                </div>
              </div>
              <div className="form-grid form-grid-2">
                <div className="field">
                  <label className="field-label" htmlFor="markdown-name">
                    Bundle file name
                  </label>
                  <input
                    id="markdown-name"
                    className="input mono"
                    value={markdownName}
                    onChange={(event) => setMarkdownName(event.target.value)}
                    placeholder="organon-skills"
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
                <div className="field">
                  <label className="field-label" htmlFor="markdown-budget">
                    Byte budget
                  </label>
                  <input
                    id="markdown-budget"
                    className="input mono"
                    type="number"
                    min={1024}
                    step={1024}
                    value={budgetBytes}
                    onChange={(event) => setBudgetBytes(event.target.value)}
                  />
                </div>
              </div>
              <div className="export-card-foot">
                <span className="export-card-note">Chat-only target class — scripts cannot be executed.</span>
                <button type="button" className="btn btn-primary" onClick={handleMarkdown} disabled={busy !== null || selectedNames.length === 0}>
                  {busy === 'markdown' ? <span className="spinner spinner-sm" aria-hidden="true" /> : <FileTextIcon size={14} />}
                  Build Markdown pack
                </button>
              </div>
            </section>

            <section className="card export-card export-card-git">
              <div className="export-card-head">
                <span className="format-icon tone-navy">
                  <CloudIcon size={18} />
                </span>
                <div>
                  <h3 className="export-card-title">Publish to Git repository</h3>
                  <p className="export-card-desc">
                    Writes the marketplace files into a local repository, stages only those paths, and optionally commits.
                  </p>
                </div>
              </div>
              <div className="form-grid form-grid-2">
                <div className="field">
                  <label className="field-label" htmlFor="git-repo">
                    Repository folder
                  </label>
                  <input
                    id="git-repo"
                    className={`input mono ${repoDir && !repoDir.trim() ? 'is-invalid' : ''}`}
                    value={repoDir}
                    onChange={(event) => setRepoDir(event.target.value)}
                    placeholder="Path to your local git repository"
                    spellCheck={false}
                    autoComplete="off"
                  />
                  <p className="field-hint-line">Must be an existing local git repository inside allowed roots.</p>
                </div>
                <div className="field">
                  <label className="field-label" htmlFor="git-subdir">
                    Subfolder <span className="field-hint">optional</span>
                  </label>
                  <input
                    id="git-subdir"
                    className="input mono"
                    value={subdir}
                    onChange={(event) => setSubdir(event.target.value)}
                    placeholder="plugins/research (optional)"
                    spellCheck={false}
                    autoComplete="off"
                  />
                  <p className="field-hint-line">Relative path inside the repository for monorepos.</p>
                </div>
              </div>
              <div className="field">
                <label className="field-label" htmlFor="git-message">
                  Commit message <span className="field-hint">optional — a default is generated</span>
                </label>
                <input
                  id="git-message"
                  className="input mono"
                  value={commitMessage}
                  onChange={(event) => setCommitMessage(event.target.value)}
                  placeholder={composeCommitMessage(pluginName.trim() || 'research-bundle', selectedNames.length)}
                  spellCheck={false}
                  autoComplete="off"
                />
              </div>
              <div className="checkbox-stack">
                <label className="switch-row">
                  <input type="checkbox" checked={commitChanges} onChange={(event) => setCommitChanges(event.target.checked)} />
                  <span className={`check-box ${commitChanges ? 'is-checked' : ''}`} aria-hidden="true">
                    {commitChanges ? <CheckIcon size={11} /> : null}
                  </span>
                  <span className="switch-row-text">
                    <strong>Commit changes</strong>
                    <span>Uses the message above. Only the marketplace paths are staged.</span>
                  </span>
                </label>
                <label className={`switch-row ${pushRemote ? 'is-warning' : ''}`}>
                  <input type="checkbox" checked={pushRemote} onChange={(event) => setPushRemote(event.target.checked)} />
                  <span className={`check-box ${pushRemote ? 'is-checked' : ''}`} aria-hidden="true">
                    {pushRemote ? <CheckIcon size={11} /> : null}
                  </span>
                  <span className="switch-row-text">
                    <strong>
                      Push to remote <span className="tag tag-amber">Opt-in network action</span>
                    </strong>
                    <span>
                      {pushRemote
                        ? 'Runs git push using your local git credentials.'
                        : 'Off by default — nothing leaves this machine.'}
                    </span>
                  </span>
                </label>
                <label className="switch-row">
                  <input type="checkbox" checked={allowDirty} onChange={(event) => setAllowDirty(event.target.checked)} />
                  <span className={`check-box ${allowDirty ? 'is-checked' : ''}`} aria-hidden="true">
                    {allowDirty ? <CheckIcon size={11} /> : null}
                  </span>
                  <span className="switch-row-text">
                    <strong>Allow uncommitted changes in the repository</strong>
                    <span>Off by default — Organon refuses to touch a dirty working tree unless you allow it.</span>
                  </span>
                </label>
              </div>
              <div className="export-card-foot">
                <span className="export-card-note">
                  {marketplaceFormat === 'claude' ? 'Claude + OpenAI compatible layout.' : 'Native Codex layout.'}
                </span>
                <button type="button" className="btn btn-primary" onClick={handleGitPublish} disabled={busy !== null || selectedNames.length === 0}>
                  {busy === 'git' ? <span className="spinner spinner-sm" aria-hidden="true" /> : <ArrowRightIcon size={14} />}
                  Export &amp; Commit to Git
                </button>
              </div>
            </section>
          </div>
        </div>

        <ResultPanel
          exportResult={exportResult}
          gitResult={gitResult}
          ack={ack}
          onAckChange={setAck}
          onConfirmPartial={confirmPartial}
          busy={busy}
          onCopy={onCopy}
        />
      </div>
    </div>
  );
}

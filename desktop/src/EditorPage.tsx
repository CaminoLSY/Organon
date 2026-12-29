import { forwardRef, useCallback, useEffect, useImperativeHandle, useRef, useState } from 'react';
import { apiCall, errorCode, errorMessage, errorStatus } from './api';
import { Modal, copyText } from './components';
import { Icon } from './icons';
import { MarkdownPreview } from './markdown';
import { HelpDot } from './visuals';
import type {
  AuditInfo,
  MatrixResponse,
  SavePackageResponse,
  SkillPackage,
} from './types';

export interface EditorHandle {
  save: () => Promise<boolean>;
  discard: () => void;
  isDirty: () => boolean;
}

interface Baseline {
  description: string;
  body: string;
  extra_frontmatter: string[];
  files: Record<string, string>;
  snapshot: string;
}

interface Props {
  skillName: string;
  matrix: MatrixResponse;
  defaultSplit: boolean;
  onBack: () => void;
  onMatrixChange: (m: MatrixResponse) => void;
  onOpenVersions: (name: string) => void;
  onSyncOutdated: (name: string) => void;
  onNotify: (msg: string, undo?: { kind: 'skill'; backupId: string; name: string }) => void;
  externalPackage: { seq: number; pkg: SkillPackage } | null;
  alias: string;
  onAliasChange: (alias: string) => void;
}

const ALLOWED_EXT = new Set([
  'md', 'markdown', 'txt', 'py', 'js', 'mjs', 'cjs', 'sh', 'ps1', 'json', 'toml', 'yaml', 'yml', 'csv', 'rs',
]);

function toBaselines(p: SkillPackage): Baseline {
  const files: Record<string, string> = {};
  for (const f of p.files) {
    if (f.path !== 'SKILL.md' && f.editable && f.text !== null) files[f.path] = f.text;
  }
  return {
    description: p.description,
    body: p.body,
    extra_frontmatter: p.extra_frontmatter ?? [],
    files,
    snapshot: p.snapshot,
  };
}

function validRelFilePath(raw: string): string | null {
  const p = raw.trim().replace(/\\/g, '/');
  if (!p || p.startsWith('/') || p.length > 160) return null;
  const parts = p.split('/');
  if (parts.length < 1 || parts.length > 3) return null;
  for (const seg of parts) {
    if (!seg || seg === '.' || seg === '..' || seg.startsWith('.')) return null;
  }
  if (p === 'SKILL.md') return null;
  const ext = parts[parts.length - 1].split('.').pop()?.toLowerCase() ?? '';
  if (!ALLOWED_EXT.has(ext)) return null;
  return p;
}

function starterContent(path: string): string {
  const ext = path.split('.').pop()?.toLowerCase();
  if (ext === 'md' || ext === 'markdown') return '# 标题\n\n在这里记录参考资料。\n';
  if (ext === 'py') return '"""Helper script."""\n\ndef main() -> None:\n    pass\n\nif __name__ == "__main__":\n    main()\n';
  if (ext === 'json') return '{\n}\n';
  return '';
}

type EditorMode = 'edit' | 'split' | 'preview';

export const EditorPage = forwardRef<EditorHandle, Props>(function EditorPage(
  {
    skillName,
    matrix,
    defaultSplit,
    onBack,
    onMatrixChange,
    onOpenVersions,
    onSyncOutdated,
    onNotify,
    externalPackage,
    alias,
    onAliasChange,
  },
  ref,
) {
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [base, setBase] = useState<Baseline | null>(null);
  const [snapshot, setSnapshot] = useState('');
  const [audit, setAudit] = useState<AuditInfo | null>(null);
  const [binaryFiles, setBinaryFiles] = useState<Array<{ path: string; size_bytes: number; binary: boolean }>>([]);

  const [draftDesc, setDraftDesc] = useState('');
  const [draftBody, setDraftBody] = useState('');
  const [extraFm, setExtraFm] = useState<string[]>([]);
  const [fileDrafts, setFileDrafts] = useState<Record<string, string>>({});
  const [removed, setRemoved] = useState<string[]>([]);
  const [activePath, setActivePath] = useState<string>('SKILL.md');

  const [mode, setMode] = useState<EditorMode>(() =>
    defaultSplit && window.innerWidth >= 1080 ? 'split' : 'edit',
  );
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [staleConflict, setStaleConflict] = useState(false);
  const [showNewFile, setShowNewFile] = useState(false);
  const [lastSavedAt, setLastSavedAt] = useState<number | null>(null);
  const [syncDismissedSnapshot, setSyncDismissedSnapshot] = useState<string>('');

  const bodyRef = useRef<HTMLTextAreaElement>(null);
  const dirtyRef = useRef(false);

  const applyPackage = useCallback((p: SkillPackage) => {
    const b = toBaselines(p);
    setBase(b);
    setSnapshot(p.snapshot);
    setAudit(p.audit);
    setBinaryFiles(
      p.files.filter((f) => f.binary || !f.editable).map((f) => ({ path: f.path, size_bytes: f.size_bytes, binary: f.binary })),
    );
    setDraftDesc(p.description);
    setDraftBody(p.body);
    setExtraFm(p.extra_frontmatter ?? []);
    setFileDrafts(b.files);
    setRemoved([]);
    setStaleConflict(false);
    setSaveError(null);
    setActivePath('SKILL.md');
  }, []);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setLoadError(null);
    apiCall<SkillPackage>('POST', '/api/skills/read', { name: skillName })
      .then((p) => {
        if (!cancelled) {
          applyPackage(p);
          setLoading(false);
        }
      })
      .catch((e) => {
        if (!cancelled) {
          setLoadError(errorMessage(e));
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [skillName, applyPackage]);

  useEffect(() => {
    if (externalPackage && externalPackage.pkg.name === skillName) {
      applyPackage(externalPackage.pkg);
    }
    // Only apply when an explicit external restore/undo delivers a newer sequence number.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [externalPackage?.seq]);

  const baseFileKeys = base ? Object.keys(base.files) : [];
  const curFileKeys = Object.keys(fileDrafts);
  const filesDiffer =
    base !== null &&
    (removed.length > 0 ||
      curFileKeys.some((k) => !(k in base.files) || fileDrafts[k] !== base.files[k]) ||
      baseFileKeys.some((k) => !removed.includes(k) && !(k in fileDrafts)));

  const dirty =
    base !== null &&
    (draftDesc !== base.description ||
      draftBody !== base.body ||
      extraFm.join('\n') !== base.extra_frontmatter.join('\n') ||
      filesDiffer);
  dirtyRef.current = dirty;

  const handleSave = useCallback(async (): Promise<boolean> => {
    if (!base || saving) return false;
    if (!draftDesc.trim()) {
      setSaveError('用途说明不能为空——模型靠这段话判断什么时候调用这个技能。');
      return false;
    }
    if (draftDesc.includes('\n') || draftDesc.includes('\r')) {
      setSaveError('用途说明请写成一段单行文字（不要包含换行）。');
      return false;
    }
    const fileEdits: Array<{ path: string; content: string }> = [];
    for (const [p, content] of Object.entries(fileDrafts)) {
      if (removed.includes(p)) continue;
      if (!(p in base.files) || base.files[p] !== content) fileEdits.push({ path: p, content });
    }
    setSaving(true);
    setSaveError(null);
    try {
      const res = await apiCall<SavePackageResponse>('POST', '/api/skills/save', {
        name: skillName,
        expected_snapshot: snapshot,
        description: draftDesc.trim(),
        body: draftBody,
        extra_frontmatter: extraFm,
        file_edits: fileEdits,
        remove_files: removed,
      });
      applyPackage(res.package);
      setAudit(res.audit);
      onMatrixChange(res.matrix);
      setLastSavedAt(Date.now());
      onNotify('已保存到技能库（旧版本已备份）', { kind: 'skill', backupId: res.backup_id, name: skillName });
      return true;
    } catch (err) {
      if (errorStatus(err) === 409 || errorCode(err) === 'stale_plan') {
        setStaleConflict(true);
      } else {
        setSaveError(errorMessage(err));
      }
      return false;
    } finally {
      setSaving(false);
    }
  }, [base, saving, draftDesc, draftBody, extraFm, fileDrafts, removed, skillName, snapshot, applyPackage, onMatrixChange, onNotify]);

  const handleDiscard = useCallback(() => {
    if (!base) return;
    setDraftDesc(base.description);
    setDraftBody(base.body);
    setExtraFm(base.extra_frontmatter);
    setFileDrafts({ ...base.files });
    setRemoved([]);
    setSaveError(null);
    setStaleConflict(false);
  }, [base]);

  useImperativeHandle(ref, () => ({ save: handleSave, discard: handleDiscard, isDirty: () => dirtyRef.current }));

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
        e.preventDefault();
        void handleSave();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [handleSave]);

  function applyWrap(prefix: string, suffix: string, placeholder: string) {
    const el = bodyRef.current;
    if (!el) return;
    const s = el.selectionStart;
    const e = el.selectionEnd;
    const sel = draftBody.slice(s, e) || placeholder;
    const next = draftBody.slice(0, s) + prefix + sel + suffix + draftBody.slice(e);
    setDraftBody(next);
    requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(s + prefix.length, s + prefix.length + sel.length);
    });
  }

  function applyLinePrefix(prefix: string) {
    const el = bodyRef.current;
    if (!el) return;
    const s = el.selectionStart;
    const e = el.selectionEnd;
    const lineStart = draftBody.lastIndexOf('\n', s - 1) + 1;
    let lineEnd = draftBody.indexOf('\n', e);
    if (lineEnd < 0) lineEnd = draftBody.length;
    const block = draftBody.slice(lineStart, lineEnd);
    const prefixed = block
      .split('\n')
      .map((l) => (l.startsWith(prefix) ? l.slice(prefix.length) : prefix + l))
      .join('\n');
    const next = draftBody.slice(0, lineStart) + prefixed + draftBody.slice(lineEnd);
    setDraftBody(next);
    requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(lineStart, lineStart + prefixed.length);
    });
  }

  function onBodyKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    if (e.key === 'Tab') {
      e.preventDefault();
      const el = e.currentTarget;
      const s = el.selectionStart;
      const t = el.selectionEnd;
      const next = draftBody.slice(0, s) + '  ' + draftBody.slice(t);
      setDraftBody(next);
      requestAnimationFrame(() => el.setSelectionRange(s + 2, s + 2));
    }
  }

  async function reloadFromDisk() {
    setLoading(true);
    try {
      const p = await apiCall<SkillPackage>('POST', '/api/skills/read', { name: skillName });
      applyPackage(p);
      onNotify('已载入磁盘上的最新版本');
    } catch (e) {
      setSaveError(errorMessage(e));
    } finally {
      setLoading(false);
    }
  }

  function copyDraft() {
    const text = activePath === 'SKILL.md' ? draftBody : fileDrafts[activePath] ?? '';
    copyText(text);
    onNotify('已把当前草稿文本复制到剪贴板');
  }

  const newPaths = Object.keys(fileDrafts).filter((k) => !(base && k in base.files));
  const tabPaths = ['SKILL.md', ...Object.keys(fileDrafts).filter((p) => !removed.includes(p) && p !== 'SKILL.md').sort()];

  // Count local storage groups where this skill is currently mounted on an outdated version.
  const outdatedTargets = (() => {
    const row = matrix.matrix_rows.find((r) => r.name === skillName);
    if (!row) return [] as string[];
    return matrix.targets
      .filter((t) => !t.cloud && row.per_target[t.id]?.status === 'drifted')
      .map((t) => t.id);
  })();
  const showSyncPrompt =
    !dirty && lastSavedAt !== null && outdatedTargets.length > 0 && syncDismissedSnapshot !== snapshot;

  if (loading && !base) {
    return <div className="empty">正在打开编辑器…</div>;
  }
  if (loadError && !base) {
    return (
      <div className="empty">
        <p>无法打开技能：{loadError}</p>
        <button type="button" className="primary" style={{ marginTop: 14 }} onClick={onBack}>
          返回技能库
        </button>
      </div>
    );
  }

  const activeText = activePath === 'SKILL.md' ? draftBody : fileDrafts[activePath] ?? '';
  const lineCount = activeText ? activeText.split('\n').length : 0;
  const charCount = activeText.length;
  const descToks = Math.ceil(new TextEncoder().encode(draftDesc).length / 4);
  const isMarkdown = activePath === 'SKILL.md' || activePath.toLowerCase().endsWith('.md');
  const nonEditableActive = activePath !== 'SKILL.md' && !(activePath in fileDrafts);

  return (
    <div className="editor-page">
      <div className="editor-head">
        <div className="editor-head-left">
          <button type="button" className="secondary-btn back-btn" onClick={onBack}>
            ← 返回
          </button>
          <div>
            <h2 className="editor-title">{alias || skillName}</h2>
            <small className="muted editor-id">
              <span className={`save-dot${dirty ? ' dirty' : ''}`} aria-hidden="true" />
              <span className="mono">{skillName}</span> · {dirty ? '未保存' : lastSavedAt ? '已保存' : '已载入'}
            </small>
          </div>
        </div>
        <div className="group" style={{ gap: 10, flexWrap: 'wrap' }}>
          <div className="seg-group" role="group" aria-label="编辑视图模式">
            <button
              type="button"
              className={`seg-btn${mode === 'edit' ? ' sel' : ''}`}
              onClick={() => setMode('edit')}
            >
              编辑
            </button>
            {isMarkdown && !nonEditableActive ? (
              <button
                type="button"
                className={`seg-btn${mode === 'split' ? ' sel' : ''}`}
                onClick={() => setMode('split')}
              >
                分栏
              </button>
            ) : null}
            {isMarkdown && !nonEditableActive ? (
              <button
                type="button"
                className={`seg-btn${mode === 'preview' ? ' sel' : ''}`}
                onClick={() => setMode('preview')}
              >
                预览
              </button>
            ) : null}
          </div>
          <button type="button" className="secondary-btn" onClick={() => onOpenVersions(skillName)}>
            版本记录
          </button>
          <button type="button" className="primary" disabled={!dirty || saving} onClick={() => void handleSave()}>
            {saving ? '保存中…' : '保存'}
          </button>
        </div>
      </div>

      {staleConflict ? (
        <div className="message" role="alert">
          <strong>技能在你编辑期间被其他程序修改，本次未覆盖。</strong>
          <p style={{ marginTop: 6 }}>可先复制草稿留底，或载入磁盘最新版本。</p>
          <div className="group" style={{ marginTop: 10, gap: 10 }}>
            <button type="button" className="secondary-btn" onClick={copyDraft}>
              复制我的草稿
            </button>
            <button type="button" className="primary" onClick={() => void reloadFromDisk()}>
              载入磁盘最新版本
            </button>
          </div>
        </div>
      ) : null}

      {saveError ? <div className="message">{saveError}</div> : null}

      {showSyncPrompt ? (
        <div className="sync-bar">
          <span>已保存 · {outdatedTargets.length} 个应用还是旧副本</span>
          <div className="group">
            <button type="button" className="link-btn muted-link" onClick={() => setSyncDismissedSnapshot(snapshot)}>
              稍后
            </button>
            <button type="button" className="primary dock-apply-btn" onClick={() => onSyncOutdated(skillName)}>
              同步到这些应用
            </button>
          </div>
        </div>
      ) : null}

      {audit && (audit.errors > 0 || audit.warnings > 0) ? (
        <details className="audit-details">
          <summary>
            静态检查有 {audit.errors > 0 ? `${audit.errors} 个问题` : ''}
            {audit.errors > 0 && audit.warnings > 0 ? '、' : ''}
            {audit.warnings > 0 ? `${audit.warnings} 条提示` : ''}
          </summary>
          <ul>
            {(audit.findings ?? []).slice(0, 20).map((f, i) => (
              <li key={i}>
                <code>{f.code}</code>
                {typeof f.line === 'number' ? `（第 ${f.line} 行）` : ''}：{f.message}
              </li>
            ))}
          </ul>
        </details>
      ) : null}

      <div className="file-tabs" role="tablist" aria-label="技能包内文件">
        {tabPaths.map((p) => {
          const isActive = activePath === p;
          const parts = p.split('/');
          const baseName = parts[parts.length - 1];
          const dirPrefix = parts.length > 1 ? `${parts.slice(0, -1).join('/')}/` : '';
          const fileDirty =
            p === 'SKILL.md'
              ? Boolean(base && (draftDesc !== base.description || draftBody !== base.body || extraFm.join('\n') !== base.extra_frontmatter.join('\n')))
              : !(base && p in base.files) || fileDrafts[p] !== base.files[p];
          return (
            <div className={`file-tab${isActive ? ' sel' : ''}`} key={p}>
              <button
                type="button"
                role="tab"
                aria-selected={isActive}
                className="file-tab-main"
                onClick={() => setActivePath(p)}
              >
                {dirPrefix ? <small className="muted">{dirPrefix}</small> : null}
                <span>{baseName}</span>
                {fileDirty ? <span className="tab-dot">•</span> : null}
              </button>
              {p !== 'SKILL.md' ? (
                <button
                  type="button"
                  className="file-tab-x"
                  aria-label={`移除文件 ${p}`}
                  title="保存时从技能包移除（旧文件有备份）"
                  onClick={() => {
                    setRemoved((prev) => (prev.includes(p) ? prev : [...prev, p]));
                    if (activePath === p) setActivePath('SKILL.md');
                  }}
                >
                  ×
                </button>
              ) : null}
            </div>
          );
        })}
        {binaryFiles.map((f) => (
          <button
            type="button"
            key={f.path}
            className={`file-tab binary-tab${activePath === f.path ? ' sel' : ''}`}
            onClick={() => setActivePath(f.path)}
            title={f.path}
          >
            {f.path.split('/').pop()}（{f.binary ? '二进制' : '只读'}）
          </button>
        ))}
        <button type="button" className="icon file-add-btn" aria-label="新建文件" title="在技能包内新建文本文件" onClick={() => setShowNewFile(true)}>
          <Icon name="plus" />
        </button>
      </div>

      {removed.length > 0 ? (
        <div className="muted removed-note">
          待保存时移除：{removed.join('、')}{' '}
          <button type="button" className="link-btn" onClick={() => setRemoved([])}>
            取消移除标记
          </button>
        </div>
      ) : null}

      {activePath === 'SKILL.md' ? (
        <div className="prop-block">
          <div className="prop-label-row">
            <span className="prop-label-left">
              <label className="prop-label" htmlFor="skill-desc-input">
                用途说明
              </label>
              <HelpDot text="模型主要靠这段话判断什么时候调用技能。写清具体任务、输入内容和使用场景，比写“全能助手”更容易被准确触发。" />
            </span>
            <span
              className="tok-chip"
              title="常驻触发描述长度：每次会话都会占用上下文（UTF-8 字节 ÷ 4 粗略估算，正文调用后才加载）"
            >
              约 {descToks} tokens
            </span>
          </div>
          <textarea
            id="skill-desc-input"
            className="field desc-area"
            rows={2}
            value={draftDesc}
            onChange={(e) => setDraftDesc(e.target.value.replace(/[\r\n]+/g, ' '))}
            placeholder="例如：当用户要求审查代码改动、检查边界条件或梳理失败原因时使用。"
          />
          <p className="muted prop-hint">写清：做什么任务、给什么输入、什么时候用</p>
          <div className="alias-row">
            <span className="muted">本机显示名</span>
            <input
              className="alias-inline-input"
              value={alias}
              placeholder={skillName}
              aria-label="本机显示名称"
              onChange={(e) => onAliasChange(e.target.value)}
            />
            <span className="lock-chip" title={`目录与技能标识固定为 ${skillName}，避免挂载链接失效`}>
              <Icon name="lock" />
              目录名固定
            </span>
          </div>
        </div>
      ) : null}

      {nonEditableActive ? (
        <div className="empty">只读资源文件，编辑其他内容时会原样保留。</div>
      ) : (
        <>
          {mode !== 'preview' && (activePath === 'SKILL.md' || activePath.toLowerCase().endsWith('.md')) ? (
            <div className="md-toolbar" role="toolbar" aria-label="Markdown 快捷格式">
              <button type="button" onClick={() => applyLinePrefix('## ')}>标题</button>
              <button type="button" onClick={() => applyWrap('**', '**', '加粗文字')}>加粗</button>
              <button type="button" onClick={() => applyWrap('*', '*', '强调文字')}>强调</button>
              <button type="button" onClick={() => applyLinePrefix('- ')}>列表</button>
              <button type="button" onClick={() => applyWrap('`', '`', '代码')}>行内代码</button>
              <button type="button" onClick={() => applyWrap('```\n', '\n```\n', 'code')}>代码块</button>
              <button type="button" onClick={() => applyWrap('[', '](references/guide.md)', '链接文字')}>链接</button>
              <span className="toolbar-hint muted" title="选中文字后点击左侧按钮添加格式">
                <kbd className="kbd-inline">Ctrl</kbd> <kbd className="kbd-inline">S</kbd> 保存
              </span>
            </div>
          ) : null}

          <div className={`editor-surface mode-${mode}`}>
            {mode !== 'preview' ? (
              <textarea
                ref={bodyRef}
                className={`editor-area${activePath !== 'SKILL.md' ? ' code-area mono' : ''}`}
                aria-label={activePath === 'SKILL.md' ? '技能指令正文' : `文件内容 ${activePath}`}
                value={activeText}
                spellCheck={false}
                onChange={(e) => {
                  const v = e.target.value;
                  if (activePath === 'SKILL.md') setDraftBody(v);
                  else setFileDrafts((prev) => ({ ...prev, [activePath]: v }));
                }}
                onKeyDown={onBodyKeyDown}
              />
            ) : null}
            {mode !== 'edit' && isMarkdown ? (
              <div className="pv-pane">
                <MarkdownPreview text={activeText} />
              </div>
            ) : null}
          </div>

          <div className="editor-status muted">
            <span>
              {activePath !== 'SKILL.md' ? `${activePath} · ` : ''}
              {newPaths.includes(activePath) ? '新文件（保存后写入）' : ''}
            </span>
            <span>{lineCount} 行 · {charCount} 字符</span>
          </div>
        </>
      )}

      {showNewFile ? (
        <NewFileModal
          onClose={() => setShowNewFile(false)}
          onCreate={(raw) => {
            const p = validRelFilePath(raw);
            if (!p) {
              return '路径需是相对路径（如 references/notes.md 或 scripts/tool.py），1–3 层目录，不含 ..，扩展名为常见文本格式，且不能叫 SKILL.md。';
            }
            if (p in fileDrafts && !removed.includes(p)) return '同名文件已存在，直接在上方标签页里编辑即可。';
            setRemoved((prev) => prev.filter((x) => x !== p));
            setFileDrafts((prev) => ({ ...prev, [p]: starterContent(p) }));
            setActivePath(p);
            setShowNewFile(false);
            return null;
          }}
        />
      ) : null}
    </div>
  );
});

function NewFileModal({ onClose, onCreate }: { onClose: () => void; onCreate: (raw: string) => string | null }) {
  const [rel, setRel] = useState('references/notes.md');
  const [err, setErr] = useState<string | null>(null);

  return (
    <Modal title="在技能包内新建文件" onClose={onClose}>
      <p className="dialog-desc">放在技能文件夹内（如 <code>references/</code> 下），保存后随包一起导出。</p>
      <label className="field-label" htmlFor="new-file-rel">
        相对路径
      </label>
      <input
        id="new-file-rel"
        className="field mono"
        value={rel}
        autoFocus
        onChange={(e) => {
          setRel(e.target.value);
          setErr(null);
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            const problem = onCreate(rel);
            if (problem) setErr(problem);
          }
        }}
      />
      {err ? <div className="message">{err}</div> : null}
      <div className="confirm">
        <button type="button" className="secondary-btn" onClick={onClose}>
          取消
        </button>
        <button
          type="button"
          className="primary"
          onClick={() => {
            const problem = onCreate(rel);
            if (problem) setErr(problem);
          }}
        >
          创建并打开
        </button>
      </div>
    </Modal>
  );
}

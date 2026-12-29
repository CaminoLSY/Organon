import { useMemo, useRef, useState } from 'react';
import { apiCall, errorMessage } from './api';
import { Modal, copyText, formatBytes } from './components';
import { Icon, skillIcon } from './icons';
import type {
  ExportResult,
  GitPublishResult,
  ImportSkillResponse,
  MatrixResponse,
  StateResponse,
} from './types';

export function NewSkillDialog({
  onClose,
  onCreated,
}: {
  onClose: () => void;
  onCreated: (name: string, matrix?: MatrixResponse) => void;
}) {
  const [mode, setMode] = useState<'create' | 'import'>('create');
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [instructions, setInstructions] = useState('');
  const [sourceDir, setSourceDir] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      if (mode === 'import') {
        if (!sourceDir.trim()) {
          setError('请填写包含 SKILL.md 的技能文件夹路径。');
          setBusy(false);
          return;
        }
        const res = await apiCall<ImportSkillResponse>('POST', '/api/skills/import', {
          source_dir: sourceDir.trim(),
        });
        onCreated(res.name, res.matrix);
      } else {
        const n = name.trim();
        if (!/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(n)) {
          setError('技能名称请使用小写英文字母、数字和短横线（例如 review-code），且以字母或数字开头。');
          setBusy(false);
          return;
        }
        if (!description.trim()) {
          setError('请用一句话说明这个技能的用途。');
          setBusy(false);
          return;
        }
        await apiCall('POST', '/api/skills/create', {
          name: n,
          description: description.trim(),
          instructions: instructions.trim(),
        });
        onCreated(n);
      }
    } catch (err) {
      setError(errorMessage(err));
      setBusy(false);
    }
  }

  return (
    <Modal title="添加技能" onClose={onClose}>
      <div className="seg-group" role="group" aria-label="添加方式" style={{ marginBottom: 14 }}>
        <button type="button" className={`seg-btn${mode === 'create' ? ' sel' : ''}`} onClick={() => { setMode('create'); setError(null); }}>
          新建技能
        </button>
        <button type="button" className={`seg-btn${mode === 'import' ? ' sel' : ''}`} onClick={() => { setMode('import'); setError(null); }}>
          导入本地文件夹
        </button>
      </div>
      <form onSubmit={submit}>
        {mode === 'create' ? (
          <>
            <p className="dialog-desc">在你的技能库文件夹中新建标准技能目录（含 SKILL.md 与 LICENSE），创建后直接进入编辑器编写内容。</p>
            <label className="field-label" htmlFor="new-skill-name">
              技能名称（稳定标识）
            </label>
            <input
              id="new-skill-name"
              className="field"
              value={name}
              maxLength={48}
              placeholder="例如 review-code"
              onChange={(e) => setName(e.target.value)}
              required
            />
            <label className="field-label" htmlFor="new-skill-desc">
              用途说明
            </label>
            <input
              id="new-skill-desc"
              className="field"
              value={description}
              maxLength={160}
              placeholder="用一句话说明它能做什么、什么时候用"
              onChange={(e) => setDescription(e.target.value)}
              required
            />
            <details>
              <summary>补充指令（可选）</summary>
              <textarea
                className="field"
                value={instructions}
                placeholder="写给 AI 的具体执行步骤（也可以留空，创建后在编辑器里写）"
                onChange={(e) => setInstructions(e.target.value)}
              />
            </details>
          </>
        ) : (
          <>
            <p className="dialog-desc">
              把电脑上一个已有的技能文件夹复制进当前技能库（复制后原文件夹保持不变）。文件夹内需包含 SKILL.md。
            </p>
            <label className="field-label" htmlFor="import-source-dir">
              本地技能文件夹路径
            </label>
            <input
              id="import-source-dir"
              className="field"
              value={sourceDir}
              placeholder="选择或输入包含 SKILL.md 的文件夹路径"
              onChange={(e) => setSourceDir(e.target.value)}
            />
          </>
        )}
        {error ? <div className="message">{error}</div> : null}
        <div className="confirm">
          <button type="button" className="secondary-btn" onClick={onClose}>
            取消
          </button>
          <button type="submit" className="primary" disabled={busy}>
            {busy ? '正在处理…' : mode === 'import' ? '导入到技能库' : '添加到技能库'}
          </button>
        </div>
      </form>
    </Modal>
  );
}

export function NewCollectionDialog({
  defaultSkills,
  onClose,
  onSaved,
}: {
  defaultSkills: string[];
  onClose: () => void;
  onSaved: (name: string) => void;
}) {
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!name.trim()) {
      setError('请给分组起一个名字。');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await apiCall('POST', '/api/collections/save', {
        name: name.trim(),
        description: description.trim(),
        skills: defaultSkills,
      });
      onSaved(name.trim());
    } catch (err) {
      setError(errorMessage(err));
      setBusy(false);
    }
  }

  return (
    <Modal title="新建分组" onClose={onClose}>
      <p className="dialog-desc">
        {defaultSkills.length > 0
          ? `将当前列表中的 ${defaultSkills.length} 个技能保存到这个分组。`
          : '分组会保存在工作区的技能配置文件中。'}
      </p>
      <form onSubmit={submit}>
        <label className="field-label" htmlFor="col-name">
          分组名称
        </label>
        <input
          id="col-name"
          className="field"
          value={name}
          maxLength={50}
          placeholder="例如 日常写作"
          onChange={(e) => setName(e.target.value)}
          required
        />
        <label className="field-label" htmlFor="col-desc">
          说明（可选）
        </label>
        <input
          id="col-desc"
          className="field"
          value={description}
          maxLength={120}
          onChange={(e) => setDescription(e.target.value)}
        />
        {error ? <div className="message">{error}</div> : null}
        <div className="confirm">
          <button type="button" className="secondary-btn" onClick={onClose}>
            取消
          </button>
          <button type="submit" className="primary" disabled={busy}>
            {busy ? '正在保存…' : '保存分组'}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function degradationReason(d: { detail?: string; reason_code: string }): string {
  switch (d.reason_code) {
    case 'scripts_not_executable':
      return '纯对话环境无法执行脚本，只会导出说明文字';
    case 'script_runtime_unverified_in_cloud_sandbox':
      return '云端沙箱未预验证此脚本运行时（云端预验证运行时为 Python）';
    case 'local_path_dependency':
      return '脚本引用了本机绝对路径，云端环境不存在该路径';
    case 'external_network_dependency':
      return '脚本依赖外部网络访问，云端沙箱可能受限';
    default:
      return d.reason_code || '';
  }
}

type ExportFormat = 'skill_zip' | 'plugin_zip' | 'marketplace' | 'markdown';

export function ExportDialog({
  matrix,
  initialSkill,
  onClose,
}: {
  matrix: MatrixResponse;
  initialSkill?: string;
  onClose: () => void;
}) {
  const allNames = useMemo(() => matrix.library.map((s) => s.name), [matrix.library]);
  const [selected, setSelected] = useState<Set<string>>(
    () => new Set(initialSkill ? [initialSkill] : allNames),
  );
  const [format, setFormat] = useState<ExportFormat>('skill_zip');
  const [pluginName, setPluginName] = useState('skill-bundle');
  const [marketplaceFormat, setMarketplaceFormat] = useState<'claude' | 'codex'>('claude');
  const [markdownName, setMarkdownName] = useState('skills-bundle');
  const [budget, setBudget] = useState('65536');
  const [outDir, setOutDir] = useState('');
  const [result, setResult] = useState<ExportResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);

  const [repoDir, setRepoDir] = useState('');
  const [subdir, setSubdir] = useState('');
  const [doCommit, setDoCommit] = useState(true);
  const [doPush, setDoPush] = useState(false);
  const [gitRes, setGitRes] = useState<GitPublishResult | null>(null);

  function toggleSkill(name: string) {
    const next = new Set(selected);
    if (next.has(name)) next.delete(name);
    else next.add(name);
    setSelected(next);
  }

  function buildPayload(extraAllow?: boolean) {
    const skills = allNames.filter((n) => selected.has(n));
    const base: Record<string, unknown> = { format, skills };
    if (outDir.trim()) base.out_dir = outDir.trim();
    if (extraAllow) base.allow_partial = true;
    if (format === 'plugin_zip' || format === 'marketplace') {
      base.plugin_name = pluginName.trim();
    }
    if (format === 'marketplace') base.marketplace_format = marketplaceFormat;
    if (format === 'markdown') {
      base.plugin_name = markdownName.trim() || 'skills-bundle';
      base.budget_bytes = Number(budget) || 65536;
    }
    return base;
  }

  async function runExport(allowPartial = false) {
    setError(null);
    if (selected.size === 0) {
      setError('请至少选择一个技能。');
      return;
    }
    if ((format === 'plugin_zip' || format === 'marketplace') && !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(pluginName.trim())) {
      setError('插件名称请使用小写字母、数字与短横线（例如 research-bundle）。');
      return;
    }
    setBusy(true);
    try {
      const res = await apiCall<ExportResult>('POST', '/api/export', buildPayload(allowPartial));
      setResult(res);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  async function runGit() {
    setError(null);
    setGitRes(null);
    if (!repoDir.trim()) {
      setError('请填写本机已有的 Git 仓库路径。');
      return;
    }
    setBusy(true);
    try {
      const res = await apiCall<GitPublishResult>('POST', '/api/export/github', {
        repo_dir: repoDir.trim(),
        format: marketplaceFormat,
        marketplace_format: marketplaceFormat,
        plugin_name: pluginName.trim() || 'skill-bundle',
        skills: allNames.filter((n) => selected.has(n)),
        subdir: subdir.trim() || undefined,
        commit: doCommit,
        push: doPush,
        allow_partial: true,
      });
      setGitRes(res);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  function copyLink(label: string, url: string) {
    copyText(url);
    setCopied(label);
    setTimeout(() => setCopied(null), 2000);
  }

  return (
    <Modal title="导出技能" onClose={onClose} wide>
      {!result ? (
        <>
          <p className="dialog-desc">
            生成可上传到 Claude、ChatGPT 或写入 Git 仓库的文件。导出完全在本地完成，除非你主动勾选推送。
          </p>

          <div className="radio-list" role="radiogroup" aria-label="导出格式">
            {(
              [
                ['skill_zip', '技能压缩包 (.zip)', '每个技能一个压缩包；文件夹名称与技能名严格一致。'],
                ['plugin_zip', '插件包 (.zip)', '将多个技能打包为一个 Claude 兼容插件，可一次上传。'],
                ['marketplace', '插件市场目录', '生成可通过 Git 导入的市场目录（默认兼容 Claude 与 OpenAI）。'],
                ['markdown', 'Markdown 文档 (.md)', '合并为纯文本说明，适合直接粘贴到项目指令。'],
              ] as Array<[ExportFormat, string, string]>
            ).map(([value, title, sub]) => (
              <label className="radio-row" key={value}>
                <input
                  type="radio"
                  name="export-format"
                  value={value}
                  checked={format === value}
                  onChange={() => setFormat(value)}
                />
                <span>
                  {title}
                  <small>{sub}</small>
                </span>
              </label>
            ))}
          </div>

          <div className="between" style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginTop: 8 }}>
            <span style={{ fontSize: 14, color: 'var(--dim)' }}>
              已选 {selected.size} 个技能
            </span>
            <span className="group">
              <button type="button" className="link-btn" onClick={() => setSelected(new Set(allNames))}>
                全选
              </button>
              <button type="button" className="link-btn" onClick={() => setSelected(new Set())}>
                清空
              </button>
            </span>
          </div>
          <div className="check-grid">
            {matrix.library.map((s) => (
              <label className="check-item" key={s.name} title={s.description}>
                <input
                  type="checkbox"
                  checked={selected.has(s.name)}
                  onChange={() => toggleSkill(s.name)}
                />
                <span>{s.name}</span>
              </label>
            ))}
          </div>

          {format === 'plugin_zip' || format === 'marketplace' ? (
            <>
              <label className="field-label" htmlFor="exp-plugin-name">
                插件名称（英文短横线）
              </label>
              <input
                id="exp-plugin-name"
                className="field"
                value={pluginName}
                onChange={(e) => setPluginName(e.target.value)}
              />
            </>
          ) : null}

          {format === 'marketplace' ? (
            <div className="radio-list" role="radiogroup" aria-label="市场格式">
              <label className="radio-row">
                <input
                  type="radio"
                  name="mp-format"
                  checked={marketplaceFormat === 'claude'}
                  onChange={() => setMarketplaceFormat('claude')}
                />
                <span>
                  Claude 与 OpenAI 通用目录<small>同时兼容 Claude 插件市场和 ChatGPT 工作区 GitHub 导入</small>
                </span>
              </label>
              <label className="radio-row">
                <input
                  type="radio"
                  name="mp-format"
                  checked={marketplaceFormat === 'codex'}
                  onChange={() => setMarketplaceFormat('codex')}
                />
                <span>
                  Codex 原生格式<small>生成 .agents/plugins/marketplace.json 与 .codex-plugin/plugin.json</small>
                </span>
              </label>
            </div>
          ) : null}

          {format === 'markdown' ? (
            <>
              <label className="field-label" htmlFor="exp-md-name">
                文档名称
              </label>
              <input
                id="exp-md-name"
                className="field"
                value={markdownName}
                onChange={(e) => setMarkdownName(e.target.value)}
              />
              <label className="field-label" htmlFor="exp-budget">
                字节上限（超出时明确列出省略部分）
              </label>
              <input
                id="exp-budget"
                className="field"
                type="number"
                min={1024}
                value={budget}
                onChange={(e) => setBudget(e.target.value)}
              />
            </>
          ) : null}

          <label className="field-label" htmlFor="exp-outdir">
            输出目录（可选，留空使用默认导出目录）
          </label>
          <input
            id="exp-outdir"
            className="field"
            value={outDir}
            placeholder="例如 ./exports"
            onChange={(e) => setOutDir(e.target.value)}
          />

          {error ? <div className="message">{error}</div> : null}

          <div className="confirm">
            <button type="button" className="secondary-btn" onClick={onClose}>
              关闭
            </button>
            <button type="button" className="primary" disabled={busy} onClick={() => runExport(false)}>
              {busy ? '正在生成…' : '生成导出文件'}
            </button>
          </div>

          <details>
            <summary>发布到本机 Git 仓库（进阶，默认不推送）</summary>
            <div style={{ marginTop: 10 }}>
              <label className="field-label" htmlFor="git-repo">
                本地仓库顶层目录路径
              </label>
              <input
                id="git-repo"
                className="field"
                value={repoDir}
                placeholder="已有的 Git 仓库路径（需干净或勾选允许脏目录）"
                onChange={(e) => setRepoDir(e.target.value)}
              />
              <label className="field-label" htmlFor="git-subdir">
                仓库内子目录（可选，导入时可作为 Path）
              </label>
              <input
                id="git-subdir"
                className="field"
                value={subdir}
                placeholder="留空则放在仓库根目录"
                onChange={(e) => setSubdir(e.target.value)}
              />
              <label className="check-item" style={{ marginTop: 8 }}>
                <input type="checkbox" checked={doCommit} onChange={(e) => setDoCommit(e.target.checked)} />
                <span>生成后创建本地提交</span>
              </label>
              <label className="check-item" style={{ marginTop: 6 }}>
                <input type="checkbox" checked={doPush} onChange={(e) => setDoPush(e.target.checked)} />
                <span>推送到远端（仅勾选时执行 git push，使用本机 git 凭证）</span>
              </label>
              {gitRes ? (
                <div className="message">
                  已写入 {gitRes.written.length} 个文件
                  {gitRes.status === 'nothing_to_commit'
                    ? '，内容与上次提交一致，无需新提交。'
                    : gitRes.pushed
                      ? '，已提交并推送到远端。'
                      : gitRes.committed
                        ? `，已在本地提交（${gitRes.commit_sha.slice(0, 8)}），尚未推送到远端。`
                        : '，未执行提交。'}
                </div>
              ) : null}
              <div className="confirm">
                <button type="button" className="primary" disabled={busy} onClick={runGit}>
                  生成并写入仓库
                </button>
              </div>
            </div>
          </details>
        </>
      ) : (
        <>
          {result.needs_confirmation ? (
            <>
              <div className="message">
                <strong>部分内容在当前目标环境无法直接运行，尚未写入任何文件。</strong>
                <ul>
                  {(result.degradations ?? []).map((d, i) => (
                    <li key={i}>
                      {d.skill ? `${d.skill} · ` : ''}
                      {d.item}：{degradationReason(d)}
                    </li>
                  ))}
                </ul>
              </div>
              <p className="muted" style={{ fontSize: 14 }}>
                如果继续导出，上述功能不会包含在成品包中。你也可以取消后只选择纯文本技能重新导出。
              </p>
              {error ? <div className="message">{error}</div> : null}
              <div className="confirm">
                <button type="button" className="secondary-btn" onClick={() => setResult(null)}>
                  返回修改选择
                </button>
                <button type="button" className="primary" disabled={busy} onClick={() => runExport(true)}>
                  {busy ? '正在导出…' : '我已了解，继续导出'}
                </button>
              </div>
            </>
          ) : (
            <>
              <p className="dialog-desc">
                导出已完成，共生成 {(result.files ?? []).length} 个文件（保存在本地导出目录）。
              </p>
              {(result.files ?? []).map((f) => (
                <div className="file-line" key={f.name}>
                  <span className="mono">{f.name}</span>
                  <small>{formatBytes(f.size_bytes)}</small>
                </div>
              ))}
              {result.degradations && result.degradations.length > 0 ? (
                <p className="muted" style={{ fontSize: 13.5, marginTop: 10 }}>
                  本包按你的确认省略了 {result.degradations.length} 项脚本或依赖，详见同目录报告或导入说明。
                </p>
              ) : null}
              <div style={{ marginTop: 16 }} className="group">
                <button
                  type="button"
                  className="secondary-btn"
                  onClick={() => copyLink('claude', 'https://claude.ai/plugins')}
                >
                  {copied === 'claude' ? '已复制链接' : '复制 Claude 导入页链接'}
                </button>
                <button
                  type="button"
                  className="secondary-btn"
                  onClick={() => copyLink('chatgpt', 'https://chatgpt.com/plugins')}
                >
                  {copied === 'chatgpt' ? '已复制链接' : '复制 ChatGPT 插件页链接'}
                </button>
              </div>
              {result.import_instructions ? (
                <details>
                  <summary>导入步骤说明</summary>
                  <p className="muted" style={{ fontSize: 14, lineHeight: 1.7, whiteSpace: 'pre-wrap' }}>
                    {result.import_instructions}
                  </p>
                </details>
              ) : null}
              <div className="confirm">
                <button type="button" className="secondary-btn" onClick={() => setResult(null)}>
                  再导出一份
                </button>
                <button type="button" className="primary" onClick={onClose}>
                  完成
                </button>
              </div>
            </>
          )}
        </>
      )}
    </Modal>
  );
}

export function TargetsDialog({
  matrix,
  state,
  onClose,
  onChanged,
}: {
  matrix: MatrixResponse;
  state: StateResponse;
  onClose: () => void;
  onChanged: () => Promise<void>;
}) {
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const [preset, setPreset] = useState('claude');
  const [customDir, setCustomDir] = useState('');
  const [busy, setBusy] = useState(false);

  const presets: Record<string, { id: string; label: string; kind: string; dir: string; cloud?: boolean }> = {
    claude: { id: 'claude-local', label: 'Claude Code（当前工作区）', kind: 'claude', dir: '.claude/skills' },
    codex: { id: 'codex-local', label: 'Codex（当前工作区）', kind: 'codex', dir: '.codex/skills' },
    opencode: { id: 'opencode-local', label: 'OpenCode（当前工作区）', kind: 'opencode', dir: '.opencode/skills' },
    gemini: { id: 'gemini-local', label: 'Gemini CLI（当前工作区）', kind: 'gemini', dir: '.gemini/skills' },
    agents: { id: 'agents-local', label: '.agents 共享目录', kind: 'agents', dir: '.agents/skills' },
    'cloud-claude': { id: 'cloud-claude', label: 'Claude 网页版（导出暂存）', kind: 'cloud_claude', dir: '', cloud: true },
    chatgpt: { id: 'chatgpt-local-export', label: 'ChatGPT（导出暂存）', kind: 'chatgpt', dir: '', cloud: true },
  };

  async function addPreset() {
    setBusy(true);
    setError(null);
    try {
      const p = presets[preset];
      const id =
        preset === 'claude-local' || Object.values(presets).some((x) => x.id === preset) || customDir.trim()
          ? `${p.id}${customDir.trim() ? '-custom' : ''}`.slice(0, 40)
          : p.id;
      await apiCall('POST', '/api/targets', {
        id: id.replace(/[^a-z0-9-]/g, '-'),
        label: customDir.trim() ? `${p.label}（自定义）` : p.label,
        kind: p.kind,
        skills_dir: customDir.trim() || p.dir || undefined,
        cloud: Boolean(p.cloud),
      });
      await onChanged();
      setNotice('已添加应用目标。');
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  async function discover() {
    setBusy(true);
    setError(null);
    try {
      await apiCall('POST', '/api/targets/discover', {});
      await onChanged();
      setNotice('已自动检查本机常用技能目录并合并新发现的应用。');
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  async function removeTarget(id: string) {
    setBusy(true);
    setError(null);
    try {
      await apiCall('POST', '/api/targets/delete', { id });
      setConfirmId(null);
      await onChanged();
      setNotice('已从列表移除（磁盘上的技能文件保持不变）。');
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title="应用与目录" onClose={onClose} wide>
      <p className="dialog-desc">
        管理 Organon 关注的目标目录。移除一项只会把它从列表拿掉，不会删除你磁盘上的任何技能文件。
      </p>

      {notice ? <div className="message">{notice}</div> : null}
      {error ? <div className="message">{error}</div> : null}

      <div className="group" style={{ marginBottom: 16, gap: 10 }}>
        <button type="button" className="secondary-btn" disabled={busy} onClick={discover}>
          自动发现本机应用目录
        </button>
      </div>

      {matrix.targets.map((t) => (
        <div key={t.id}>
          <div className="entry">
            <span>
              {t.label}
              <small style={{ display: 'block' }}>
                {t.cloud ? '云端导出暂存（不计入本机启用数）' : `已安装 ${t.mounted_count} 个技能`}
                {(t.shared_directories_with ?? []).length > 0 ? ' · 与其他目标共用目录' : ''}
              </small>
            </span>
            <button type="button" className="link-btn" onClick={() => setConfirmId(confirmId === t.id ? null : t.id)}>
              {confirmId === t.id ? '取消' : '移除'}
            </button>
          </div>
          {confirmId === t.id ? (
            <div className="message" style={{ marginTop: 8 }}>
              仅从 Organon 列表移除「{t.label}」，不会删除磁盘上的任何技能。
              <div style={{ marginTop: 8 }}>
                <button type="button" className="primary" disabled={busy} onClick={() => removeTarget(t.id)}>
                  确认移除
                </button>
              </div>
            </div>
          ) : null}
        </div>
      ))}

      {matrix.shared_directories && matrix.shared_directories.length > 0 ? (
        <p className="muted" style={{ fontSize: 13.5, marginTop: 12 }}>
          检测到 {matrix.shared_directories.length} 组目录共用同一物理文件夹；对其中任意一项开关都会同时影响共用该目录的其他应用。
        </p>
      ) : null}

      <details style={{ marginTop: 22 }}>
        <summary>添加目标目录</summary>
        <div style={{ marginTop: 10 }}>
          <label className="field-label" htmlFor="target-preset">
            预设类型
          </label>
          <select
            id="target-preset"
            className="field"
            value={preset}
            onChange={(e) => setPreset(e.target.value)}
          >
            <option value="claude">Claude Code（工作区相对目录）</option>
            <option value="codex">Codex（工作区相对目录）</option>
            <option value="opencode">OpenCode（工作区相对目录）</option>
            <option value="gemini">Gemini CLI（工作区相对目录）</option>
            <option value="agents">.agents 通用目录</option>
            <option value="cloud-claude">Claude 网页版导出暂存</option>
            <option value="chatgpt">ChatGPT 导出暂存</option>
          </select>
          <label className="field-label" htmlFor="target-dir">
            技能目录路径（留空使用预设相对路径；自定义绝对路径需在允许范围内）
          </label>
          <input
            id="target-dir"
            className="field"
            value={customDir}
            placeholder="例如 .claude/skills"
            onChange={(e) => setCustomDir(e.target.value)}
          />
          <div className="confirm">
            <button type="button" className="primary" disabled={busy} onClick={addPreset}>
              添加目标
            </button>
          </div>
          <p className="muted" style={{ fontSize: 13 }}>
            工作区标签：{state.workspace_label}。加入列表不会立即在磁盘创建目录，只在应用更改时写入。
          </p>
        </div>
      </details>
    </Modal>
  );
}

export function SearchDialog({
  matrix,
  dark,
  view,
  onOpenSkill,
  onAction,
  onClose,
}: {
  matrix: MatrixResponse;
  dark: boolean;
  view: 'list' | 'matrix';
  onOpenSkill: (name: string) => void;
  onAction: (action: 'toggle-view' | 'toggle-dark' | 'new-skill' | 'export' | 'targets' | 'open-settings' | 'open-history') => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState('');
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const matchedSkills = useMemo(() => {
    const q = query.trim().toLowerCase();
    return matrix.library
      .filter((s) => !q || `${s.name} ${s.description}`.toLowerCase().includes(q))
      .slice(0, 12);
  }, [matrix.library, query]);

  const actions = useMemo(() => {
    const all = [
      {
        label: '添加新技能',
        keywords: '新建 创建 add create new',
        run: () => onAction('new-skill'),
      },
      { label: '导出技能', keywords: 'export zip plugin 导出', run: () => onAction('export') },
      {
        label: view === 'matrix' ? '切换到列表视图' : '切换到矩阵视图',
        keywords: '矩阵 列表 list matrix view 视图',
        run: () => onAction('toggle-view'),
      },
      {
        label: dark ? '切换为浅色模式' : '切换为深色模式',
        keywords: '深色 浅色 dark light theme 主题 夜间',
        run: () => onAction('toggle-dark'),
      },
      { label: '管理应用与目录', keywords: 'targets apps 应用 目录 管理', run: () => onAction('targets') },
      { label: '打开设置', keywords: 'settings preference 设置 偏好 主题', run: () => onAction('open-settings') },
      { label: '查看最近变更（可撤销）', keywords: 'history undo 历史 撤销 记录', run: () => onAction('open-history') },
    ];
    const q = query.trim().toLowerCase();
    if (!q) return all;
    return all.filter((a) => `${a.label} ${a.keywords}`.toLowerCase().includes(q));
  }, [view, dark, onAction, query]);

  const totalItems = matchedSkills.length + actions.length;
  const cursor = Math.min(activeIdx, Math.max(0, totalItems - 1));

  return (
    <Modal title="搜索技能" onClose={onClose}>
      <input
        ref={inputRef}
        className="field"
        autoFocus
        value={query}
        aria-label="搜索技能"
        placeholder="输入技能名称或用途关键词"
        onChange={(e) => {
          setQuery(e.target.value);
          setActiveIdx(0);
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown') {
            e.preventDefault();
            setActiveIdx((i) => Math.min(totalItems - 1, i + 1));
          } else if (e.key === 'ArrowUp') {
            e.preventDefault();
            setActiveIdx((i) => Math.max(0, i - 1));
          } else if (e.key === 'Enter') {
            e.preventDefault();
            if (cursor < matchedSkills.length) {
              const s = matchedSkills[cursor];
              if (s) onOpenSkill(s.name);
            } else {
              const a = actions[cursor - matchedSkills.length];
              if (a) a.run();
            }
          }
        }}
      />
      <div role="listbox" aria-label="搜索结果">
        {matchedSkills.map((s, i) => (
          <button
            type="button"
            className={`result${i === cursor ? ' active-item' : ''}`}
            key={s.name}
            onMouseEnter={() => setActiveIdx(i)}
            onClick={() => onOpenSkill(s.name)}
          >
            <Icon name={skillIcon(s.name)} className="sk" />
            <span className="result-text">
              <b>{s.name}</b>
              <small>{s.description}</small>
            </span>
          </button>
        ))}
        {matchedSkills.length === 0 ? <p className="muted" style={{ padding: '10px 4px' }}>未找到匹配技能</p> : null}
      </div>
      <div style={{ borderTop: '1px solid var(--line)', marginTop: 12, paddingTop: 10 }}>
        {actions.map((a, i) => {
          const idx = matchedSkills.length + i;
          return (
            <button
              type="button"
              className={`result${idx === cursor ? ' active-item' : ''}`}
              key={a.label}
              onMouseEnter={() => setActiveIdx(idx)}
              onClick={a.run}
            >
              <span className="result-text">
                <b style={{ fontWeight: 500, color: 'var(--dim)' }}>{a.label}</b>
              </span>
            </button>
          );
        })}
      </div>
    </Modal>
  );
}


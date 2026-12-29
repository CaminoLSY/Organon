import { useEffect, useMemo, useState } from 'react';
import { apiCall, errorMessage } from './api';
import { Switch, copyText } from './components';
import { Icon } from './icons';
import { buildStorageGroups, type StorageGroup } from './model';
import type { MatrixResponse, SkillDetail } from './types';

interface Props {
  name: string;
  matrix: MatrixResponse;
  isOn: (targetId: string, skill: string) => boolean;
  onToggleSwitch: (targetId: string, skill: string) => void;
  togglingKey: string | null;
  isFavorite: boolean;
  onToggleFavorite: () => void;
  onEdit: (skillName: string) => void;
  onExport: (skillName: string) => void;
  onOpenVersions: (skillName: string) => void;
  alias: string;
  onAliasChange: (alias: string) => void;
  developerDetails: boolean;
  onClose: () => void;
}

function levelText(level?: string): string {
  if (level === 'full') return '完整支持';
  if (level === 'partial') return '部分脚本需省略';
  if (level === 'unsupported') return '不适用';
  return '未检测';
}

export function DetailDrawer({
  name,
  matrix,
  isOn,
  onToggleSwitch,
  togglingKey,
  isFavorite,
  onToggleFavorite,
  onEdit,
  onExport,
  onOpenVersions,
  alias,
  onAliasChange,
  developerDetails,
  onClose,
}: Props) {
  const [detail, setDetail] = useState<SkillDetail | null>(null);
  const [detailErr, setDetailErr] = useState<string | null>(null);
  const [techOpen, setTechOpen] = useState<boolean>(developerDetails);

  useEffect(() => {
    setTechOpen(developerDetails);
  }, [name, developerDetails]);

  useEffect(() => {
    let cancelled = false;
    setDetail(null);
    setDetailErr(null);
    apiCall<SkillDetail>('POST', '/api/skill-detail', { name })
      .then((d) => {
        if (!cancelled) setDetail(d);
      })
      .catch((e) => {
        if (!cancelled) setDetailErr(errorMessage(e));
      });
    return () => {
      cancelled = true;
    };
  }, [name]);

  const storageGroups = useMemo(() => buildStorageGroups(matrix), [matrix]);
  const lib = matrix.library.find((s) => s.name === name);
  const row = matrix.matrix_rows.find((r) => r.name === name);
  const desc = detail?.description || lib?.description || '这个技能尚未添加说明。';
  const cloudTargets = matrix.targets.filter((t) => t.cloud);

  const compat = detail?.compatibility;
  const degradations = compat?.degradations ?? [];
  const displayTitle = alias.trim() || name;
  const descTokens = lib?.est_desc_tokens ?? Math.ceil(new TextEncoder().encode(desc).length / 4);

  const sharedNotes = storageGroups
    .filter((g) => g.subLabels.length > 0)
    .map(
      (g) =>
        `${g.label} 与 ${g.subLabels.join('、')} 指向同一个文件夹，这里的开关只执行一次物理写入，但会同时影响它们。`,
    );

  return (
    <aside className="detail-panel" aria-label="技能详情">
      <div className="detail-top">
        <span className="detail-eyebrow">技能详情</span>
        <div className="group" style={{ gap: 6 }}>
          <button
            type="button"
            className={`icon fav${isFavorite ? ' on' : ''}`}
            aria-label="收藏"
            title={isFavorite ? '取消收藏' : '收藏'}
            aria-pressed={isFavorite}
            onClick={onToggleFavorite}
          >
            <Icon name="star" />
          </button>
          <button type="button" className="icon" aria-label="关闭详情" onClick={onClose}>
            <Icon name="x" />
          </button>
        </div>
      </div>

      <div className="detail-scroll">
        <h2 className="detail-title">{displayTitle}</h2>
        {alias.trim() ? <div className="mono muted detail-stable-id">{name}</div> : null}
        <p className="detail-desc">{desc}</p>

        <div className="drawer-edit-cta">
          <button type="button" className="primary edit-cta-btn" onClick={() => onEdit(name)}>
            <Icon name="pen" />
            编辑技能内容
          </button>
          <span className="muted" style={{ fontSize: 12.5 }}>
            修改说明、指令与参考文件
          </span>
        </div>

        <section className="detail-section" aria-label="启用的应用">
          <h3 className="detail-h3">应用到哪些环境</h3>
          {storageGroups.map((g: StorageGroup) => {
            const on = isOn(g.repId, name);
            const cell = row?.per_target[g.repId];
            const key = `${g.repId}::${name}`;
            const busy = togglingKey === key;
            return (
              <div className="entry" key={g.key}>
                <span>
                  {g.label}
                  {developerDetails && cell?.status ? (
                    <small className="entry-inline-note mono"> · {cell.status}</small>
                  ) : null}
                  {g.subLabels.length > 0 ? (
                    <small style={{ display: 'block', fontSize: 12.5 }}>与 {g.subLabels.join('、')} 共用目录</small>
                  ) : on && cell?.status === 'drifted' ? (
                    <small className="entry-note">与技能库版本不同</small>
                  ) : null}
                </span>
                <Switch checked={on} label={g.label} onChange={() => !busy && onToggleSwitch(g.repId, name)} />
              </div>
            );
          })}
          {storageGroups.length === 0 ? <p className="muted">尚未配置本地应用。</p> : null}
          {sharedNotes.length > 0 ? <p className="muted detail-small-note">{sharedNotes[0]}</p> : null}
          <p className="muted detail-small-note">开关直接生效（自动备份），完成后弹出「撤销」可一键还原。</p>
        </section>

        <div className="alias-box">
          <label className="muted alias-box-label" htmlFor="drawer-alias-input">
            本机显示名称（可选，仅自己看到）
          </label>
          <input
            id="drawer-alias-input"
            className="field alias-field"
            value={alias}
            placeholder={name}
            onChange={(e) => onAliasChange(e.target.value)}
          />
          <p className="muted detail-small-note">保留原技能目录名 <code>{name}</code> 不变；跨应用挂载与同步不受影响。</p>
        </div>

        <details>
          <summary>云端导出（上传状态需在网页端确认）</summary>
          <div style={{ marginTop: 6 }}>
            {cloudTargets.map((t) => (
              <div className="entry" key={t.id}>
                <span>
                  {t.label}
                  {row?.per_target[t.id]?.status === 'exported_unverified' ? (
                    <small className="entry-note">已暂存导出（未验证）</small>
                  ) : null}
                </span>
                <Switch
                  checked={isOn(t.id, name)}
                  label={`${t.label} 导出暂存`}
                  onChange={() => onToggleSwitch(t.id, name)}
                />
              </div>
            ))}
            <p className="muted detail-small-note">只写入本地暂存目录，不会自动上传到网页应用。</p>
          </div>
        </details>

        <details>
          <summary>依赖与兼容性</summary>
          <div className="detail-body-text">
            <p>
              本地应用：{levelText(compat?.local_harness)}；云端代码环境：{levelText(compat?.cloud_code_execution)}；纯对话环境：{levelText(compat?.chat_only)}。
            </p>
            {degradations.length > 0 ? (
              <ul style={{ paddingLeft: 18, color: 'var(--dim)', marginTop: 8 }}>
                {degradations.map((d, i) => (
                  <li key={`${d.item}-${i}`}>
                    <code>{d.item}</code>：{d.detail || d.reason_code}
                  </li>
                ))}
              </ul>
            ) : detail ? (
              <p className="muted detail-small-note">未检测到需要省略的脚本依赖。</p>
            ) : null}
            <p className="muted detail-small-note">{detail?.compatibility_note || '静态能力检查，不代表模型表现。'}</p>
          </div>
        </details>

        <details open={techOpen} onToggle={(e) => setTechOpen(e.currentTarget.open)}>
          <summary>技术信息</summary>
          <dl className="kv">
            <dt>技能标识</dt>
            <dd className="mono">{name}</dd>
            <dt>触发描述开销</dt>
            <dd>约 {descTokens} tokens（常驻元数据，字节估算）</dd>
            <dt>正文调用开销</dt>
            <dd>约 {lib?.est_tokens ?? detail?.est_tokens ?? 0} tokens（调用加载后，字节估算）</dd>
            <dt>内容哈希</dt>
            <dd>
              <button
                type="button"
                className="link-btn mono"
                onClick={() => lib && copyText(lib.tree_sha256)}
                title="点击复制完整 SHA-256"
              >
                sha256 {(lib?.tree_sha256 || detail?.tree_sha256 || '').slice(0, 12)}…
              </button>
            </dd>
            <dt>静态检查</dt>
            <dd>
              {(lib?.audit.status ?? detail?.audit.status) === 'ok'
                ? '通过'
                : `${lib?.audit.errors ?? detail?.audit.errors ?? 0} 个问题`}
            </dd>
            {developerDetails ? (
              <>
                <dt>目录位置</dt>
                <dd className="mono">{lib?.dir_name ?? name}</dd>
                <dt>文件数</dt>
                <dd>{lib?.files_count ?? detail?.files_count ?? 0} 个文件</dd>
              </>
            ) : null}
          </dl>
          {detailErr ? <p className="muted detail-small-note">{detailErr}</p> : null}
        </details>

        <details key={`${name}-ver`}>
          <summary>版本与恢复</summary>
          <p className="muted detail-small-note">查看每次保存前的自动备份，随时恢复到之前的版本（恢复本身也可撤销）。</p>
          <button type="button" className="secondary-btn" style={{ marginTop: 8 }} onClick={() => onOpenVersions(name)}>
            查看版本记录
          </button>
        </details>
      </div>

      <div className="detail-footer">
        <button type="button" className="secondary-btn" onClick={() => onExport(name)}>
          导出
        </button>
        <button type="button" className="primary" onClick={() => onEdit(name)}>
          编辑
        </button>
      </div>
    </aside>
  );
}

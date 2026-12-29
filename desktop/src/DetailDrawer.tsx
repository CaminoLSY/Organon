import { useEffect, useMemo, useState } from 'react';
import { apiCall, errorMessage } from './api';
import { Switch, copyText } from './components';
import { Icon } from './icons';
import { buildStorageGroups, type StorageGroup } from './model';
import { degradationShort, EnvPills, EnvStatusBadge, HelpDot, ShareDiagram } from './visuals';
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
  const cloudOnCount = cloudTargets.filter((t) => isOn(t.id, name)).length;

  const compat = detail?.compatibility;
  const degradations = compat?.degradations ?? [];
  const displayTitle = alias.trim() || name;
  const descTokens = lib?.est_desc_tokens ?? Math.ceil(new TextEncoder().encode(desc).length / 4);
  const sharedGroups = storageGroups.filter((g) => g.subLabels.length > 0);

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
        </div>

        <section className="detail-section" aria-label="启用的应用">
          <h3 className="detail-h3">
            应用开关
            <HelpDot text="开关立即生效并自动备份，可在弹出的提示条中一键「撤销」。停用只解除这里的挂载或移入本地备份，不会删除链接指向的源文件。" />
          </h3>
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
                  {on && cell?.status === 'drifted' ? (
                    <small className="entry-note">与库版本不同</small>
                  ) : g.subLabels.length > 0 ? (
                    <small className="entry-note">与 {g.subLabels.join('、')} 共用</small>
                  ) : null}
                </span>
                <Switch checked={on} label={g.label} onChange={() => !busy && onToggleSwitch(g.repId, name)} />
              </div>
            );
          })}
          {storageGroups.length === 0 ? <p className="muted">尚未配置本地应用。</p> : null}
          {sharedGroups.map((g) => (
            <ShareDiagram key={g.key} mainLabel={g.label} subLabels={g.subLabels} />
          ))}
        </section>

        <div className="alias-box">
          <label className="muted alias-box-label" htmlFor="drawer-alias-input">
            本机显示名
            <HelpDot text="只改你在本机界面看到的名字，保存在本机设置中；原技能目录名与文件内容保持不变，挂载和同步不受影响。" />
          </label>
          <input
            id="drawer-alias-input"
            className="field alias-field"
            value={alias}
            placeholder={name}
            onChange={(e) => onAliasChange(e.target.value)}
          />
        </div>

        {cloudTargets.length > 0 ? (
          <details>
            <summary>
              <span className="sum-left">云端导出</span>
              <span className="sum-right">
                <span className="sum-mini-note">{cloudOnCount > 0 ? `已暂存 ${cloudOnCount}` : '仅本地暂存'}</span>
                <Icon name="next" className="sum-caret" />
              </span>
            </summary>
            <div style={{ marginTop: 6 }}>
              {cloudTargets.map((t) => (
                <div className="entry" key={t.id}>
                  <span>
                    {t.label}
                    {row?.per_target[t.id]?.status === 'exported_unverified' ? (
                      <small className="entry-note">本地已暂存</small>
                    ) : null}
                  </span>
                  <Switch
                    checked={isOn(t.id, name)}
                    label={`${t.label} 导出暂存`}
                    onChange={() => onToggleSwitch(t.id, name)}
                  />
                </div>
              ))}
              <p className="muted detail-small-note">需手动上传到网页应用后才会生效。</p>
            </div>
          </details>
        ) : null}

        <details>
          <summary>
            <span className="sum-left">兼容性</span>
            <span className="sum-right">
              <EnvPills compat={compat} />
              <Icon name="next" className="sum-caret" />
            </span>
          </summary>
          <div className="detail-body-text">
            <div className="env-detail-list">
              <div className="env-detail-row">
                <span>本地应用（Claude Code、Codex 等）</span>
                <EnvStatusBadge kind="local" label="本地" level={compat?.local_harness} />
              </div>
              <div className="env-detail-row">
                <span>云端代码环境</span>
                <EnvStatusBadge kind="cloud" label="云端" level={compat?.cloud_code_execution} />
              </div>
              <div className="env-detail-row">
                <span>纯对话环境</span>
                <EnvStatusBadge kind="chat" label="对话" level={compat?.chat_only} />
              </div>
            </div>
            {degradations.length > 0 ? (
              <ul className="deg-list">
                {degradations.map((d, i) => (
                  <li key={`${d.item}-${i}`} title={d.detail || d.reason_code}>
                    <code>{d.item}</code>
                    <span>{degradationShort(d)}</span>
                  </li>
                ))}
              </ul>
            ) : detail ? (
              <p className="muted detail-small-note">未检测到脚本或路径限制。</p>
            ) : null}
            <p className="muted detail-small-note">{detail?.compatibility_note || '静态能力检查，不代表模型实际表现。'}</p>
          </div>
        </details>

        <details open={techOpen} onToggle={(e) => setTechOpen(e.currentTarget.open)}>
          <summary>
            <span className="sum-left">技术信息</span>
            <span className="sum-right">
              <Icon name="next" className="sum-caret" />
            </span>
          </summary>
          <dl className="kv">
            <dt>技能标识</dt>
            <dd className="mono">{name}</dd>
            <dt>触发描述</dt>
            <dd title="常驻元数据：每次会话都会载入的描述长度，UTF-8 字节 ÷ 4 粗略估算">
              约 {descTokens} tokens（常驻·估算）
            </dd>
            <dt>正文开销</dt>
            <dd title="正文在技能被调用后才加载，SKILL.md 字节 ÷ 4 粗略估算">
              约 {lib?.est_tokens ?? detail?.est_tokens ?? 0} tokens（调用后·估算）
            </dd>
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
          <summary>
            <span className="sum-left">版本记录</span>
            <span className="sum-right">
              <Icon name="next" className="sum-caret" />
            </span>
          </summary>
          <p className="muted detail-small-note">每次保存前自动完整备份。</p>
          <button type="button" className="secondary-btn" style={{ marginTop: 8 }} onClick={() => onOpenVersions(name)}>
            查看与恢复版本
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

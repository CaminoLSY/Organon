import { useEffect, useState } from 'react';
import { apiCall, errorMessage } from './api';
import { Switch, copyText } from './components';
import { Icon } from './icons';
import type { MatrixResponse, SkillDetail } from './types';

interface Props {
  name: string;
  matrix: MatrixResponse;
  isOn: (targetId: string, skill: string) => boolean;
  isStaged: (targetId: string, skill: string) => boolean;
  onToggle: (targetId: string, skill: string) => void;
  isFavorite: boolean;
  onToggleFavorite: () => void;
  onExport: (skillName: string) => void;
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
  isStaged,
  onToggle,
  isFavorite,
  onToggleFavorite,
  onExport,
  onClose,
}: Props) {
  const [detail, setDetail] = useState<SkillDetail | null>(null);
  const [detailErr, setDetailErr] = useState<string | null>(null);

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

  const lib = matrix.library.find((s) => s.name === name);
  const row = matrix.matrix_rows.find((r) => r.name === name);
  const desc = detail?.description || lib?.description || '这个技能尚未添加说明。';
  const localTargets = matrix.targets.filter((t) => !t.cloud);
  const cloudTargets = matrix.targets.filter((t) => t.cloud);

  const sharedNotes: string[] = [];
  for (const group of matrix.shared_directories || []) {
    const labels = group.targets
      .map((id) => matrix.targets.find((t) => t.id === id)?.label || id)
      .filter(Boolean);
    if (labels.length >= 2) {
      sharedNotes.push(`${labels.join(' 与 ')} 共用同一文件夹，在其中一边的更改会同时反映到另一边。`);
    }
  }

  const compat = detail?.compatibility;
  const degradations = compat?.degradations ?? [];

  return (
    <aside className="detail-panel" aria-label="技能详情">
      <div className="detail-top">
        <span className="detail-eyebrow">技能详情</span>
        <button type="button" className="icon" aria-label="关闭详情" onClick={onClose}>
          <Icon name="x" />
        </button>
      </div>

      <div className="detail-scroll">
        <h2 className="detail-title">{name}</h2>
        <p className="detail-desc">{desc}</p>

        <section className="detail-section" aria-label="启用的应用">
          <h3 className="detail-h3">启用的应用</h3>
          {localTargets.map((t) => {
            const on = isOn(t.id, name);
            const staged = isStaged(t.id, name);
            const shared = (t.shared_directories_with ?? []).length > 0;
            const cell = row?.per_target[t.id];
            let note = staged ? '待应用' : on && cell?.status === 'drifted' ? '与技能库版本不同' : '';
            if (staged && on && cell?.status === 'drifted') note = '待更新 · 待应用';
            return (
              <div className="entry" key={t.id}>
                <span>
                  {t.label}
                  {shared ? <small className="entry-inline-note"> · 共享目录</small> : null}
                  {note ? <small className={staged ? 'entry-note warm' : 'entry-note'}>{note}</small> : null}
                </span>
                <Switch checked={on} label={t.label} onChange={() => onToggle(t.id, name)} />
              </div>
            );
          })}
          {localTargets.length === 0 ? <p className="muted">尚未配置本地应用。</p> : null}
          {sharedNotes.length > 0 ? (
            <p className="muted detail-small-note">
              {sharedNotes[0]}
              {sharedNotes.length > 1 ? `（另有 ${sharedNotes.length - 1} 组共享目录）` : ''}
            </p>
          ) : null}
        </section>

        <details>
          <summary>云端导出（上传状态需在网页端确认）</summary>
          <div style={{ marginTop: 6 }}>
            {cloudTargets.map((t) => (
              <div className="entry" key={t.id}>
                <span>
                  {t.label}
                  {isStaged(t.id, name) ? <small className="entry-note">导出暂存待更新</small> : null}
                </span>
                <Switch
                  checked={isOn(t.id, name)}
                  label={`${t.label} 导出暂存`}
                  onChange={() => onToggle(t.id, name)}
                />
              </div>
            ))}
            {cloudTargets.length === 0 ? (
              <p className="muted detail-small-note">未配置云端导出镜像；可直接在下方导出文件上传。</p>
            ) : (
              <p className="muted detail-small-note">
                这里只写入本地导出暂存目录，不会自动上传网页应用；也不会改动原始技能源文件。
              </p>
            )}
          </div>
        </details>

        <details>
          <summary>兼容性</summary>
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
            <p className="muted detail-small-note">
              {detail?.compatibility_note || '静态能力检查，不代表模型表现。'}
            </p>
          </div>
        </details>

        <details>
          <summary>技术信息</summary>
          {detail ? (
            <dl className="kv">
              <dt>技能目录名</dt>
              <dd className="mono">{name}</dd>
              <dt>估算上下文</dt>
              <dd>约 {detail.est_tokens} tokens（粗略估算）</dd>
              <dt>文件数量</dt>
              <dd>{detail.files_count} 个文件</dd>
              <dt>内容哈希</dt>
              <dd>
                <button
                  type="button"
                  className="link-btn mono"
                  onClick={() => copyText(detail.tree_sha256)}
                  title="点击复制完整 SHA-256"
                >
                  sha256 {detail.tree_sha256.slice(0, 12)}…
                </button>
              </dd>
              <dt>静态检查</dt>
              <dd>
                {detail.audit.status === 'ok'
                  ? '通过'
                  : `${detail.audit.errors} 个问题，${detail.audit.warnings} 条提示`}
              </dd>
            </dl>
          ) : (
            <p className="muted detail-small-note">
              {detailErr ? `读取详情失败：${detailErr}` : '正在读取详情…'}
            </p>
          )}
        </details>
      </div>

      <div className="detail-footer">
        <div className="group" style={{ gap: 10 }}>
          <button
            type="button"
            className={`icon fav${isFavorite ? ' on' : ''}`}
            aria-label="收藏"
            aria-pressed={isFavorite}
            onClick={onToggleFavorite}
          >
            <Icon name="star" />
          </button>
          <button type="button" className="secondary-btn" onClick={() => onExport(name)}>
            导出技能
          </button>
        </div>
        <button type="button" className="secondary-btn" onClick={onClose}>
          完成
        </button>
      </div>
    </aside>
  );
}

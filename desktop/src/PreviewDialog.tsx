import { Modal } from './components';
import { DiffStat } from './visuals';
import type { MatrixResponse, PlanAction, PlanResponse } from './types';

const OP_LABEL: Record<string, string> = {
  add: '添加',
  remove: '移除',
  update: '更新',
};

function reasonText(a: PlanAction): string {
  if (a.entry_kind_after === 'symlink') return '链接挂载';
  return '';
}

export function PreviewDialog({
  plan,
  loading,
  busy,
  notice,
  matrix,
  onClose,
  onApply,
}: {
  plan: PlanResponse | null;
  loading: boolean;
  busy: boolean;
  notice: string | null;
  matrix: MatrixResponse;
  onClose: () => void;
  onApply: () => void;
}) {
  const changed = (plan?.actions ?? []).filter((a) => a.op !== 'unchanged');
  const byTarget: Array<{ id: string; label: string; items: PlanAction[] }> = [];
  for (const a of changed) {
    let group = byTarget.find((g) => g.id === a.target_id);
    if (!group) {
      group = {
        id: a.target_id,
        label: matrix.targets.find((t) => t.id === a.target_id)?.label || a.target_id,
        items: [],
      };
      byTarget.push(group);
    }
    group.items.push(a);
  }

  return (
    <Modal title="预览变更" onClose={onClose} wide>
      <p className="dialog-desc">
        {loading
          ? '正在核对当前磁盘状态…'
          : changed.length > 0
            ? `共 ${changed.length} 项更改，确认后才写入磁盘`
            : '当前状态已与选择一致，无需写入'}
      </p>

      {notice ? <div className="message">{notice}</div> : null}

      {byTarget.map((g) => (
        <section key={g.id} style={{ marginTop: 16 }}>
          <h3 style={{ fontSize: 15, fontWeight: 600, marginBottom: 4 }}>
            {g.label}
            <small style={{ fontWeight: 400, fontSize: 12.5, color: 'var(--dim)', marginLeft: 8 }}>{g.items.length} 项</small>
          </h3>
          {g.items.map((a, i) => (
            <div className="plan-item" key={`${a.skill}-${a.target_id}-${i}`}>
              <div className="plan-item-top">
                <span>
                  <span className={`op-pill op-${a.op}`}>{OP_LABEL[a.op] || a.op}</span>
                  <b>{a.skill}</b>
                </span>
                <span className="group" style={{ gap: 10 }}>
                  <DiffStat diff={a.diff} />
                  {reasonText(a) ? (
                    <span style={{ fontSize: 12.5, color: 'var(--dim)' }}>{reasonText(a)}</span>
                  ) : null}
                </span>
              </div>
              {a.diff && a.diff.length > 0 ? (
                <details>
                  <summary>查看 SKILL.md 差异（{a.diff.length} 行）</summary>
                  <pre className="diff-block">
                    {a.diff.map((l, idx) => (
                      <div
                        key={idx}
                        className={l.kind === '+' ? 'diff-add' : l.kind === '-' ? 'diff-del' : undefined}
                      >
                        {l.kind === ' ' ? ' ' : l.kind}
                        {l.text}
                      </div>
                    ))}
                  </pre>
                </details>
              ) : null}
            </div>
          ))}
        </section>
      ))}

      {plan?.warnings && plan.warnings.length > 0 ? (
        <div className="message">
          <ul>
            {plan.warnings.map((w, i) => (
              <li key={i}>{w}</li>
            ))}
          </ul>
        </div>
      ) : null}

      <p className="muted" style={{ fontSize: 13, marginTop: 16 }}>
        应用前自动备份，可一键撤销；移除链接不会删除源文件。
      </p>

      <div className="confirm">
        <button type="button" className="secondary-btn" onClick={onClose}>
          返回
        </button>
        {changed.length > 0 ? (
          <button type="button" className="primary" onClick={onApply} disabled={loading || busy}>
            {busy ? '正在应用…' : loading ? '核对中…' : '应用更改'}
          </button>
        ) : null}
      </div>
    </Modal>
  );
}

import { useCallback, useEffect, useState } from 'react';
import { apiCall, errorMessage } from './api';
import { Modal } from './components';
import { formatBackupTime } from './model';
import type {
  HistoryItem,
  MatrixResponse,
  RestorePackageResponse,
  SkillPackage,
} from './types';

export function HistoryDialog({
  matrix,
  onMatrixChange,
  onNotify,
  onClose,
}: {
  matrix: MatrixResponse;
  onMatrixChange: (m: MatrixResponse) => void;
  onNotify: (msg: string) => void;
  onClose: () => void;
}) {
  const [items, setItems] = useState<HistoryItem[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const res = await apiCall<{ transactions: HistoryItem[] }>('GET', '/api/history');
      setItems(res.transactions ?? []);
      setError(null);
    } catch (err) {
      setError(errorMessage(err));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  async function undoOne(txnId: string) {
    setBusyId(txnId);
    try {
      const res = await apiCall<{ undone: boolean; matrix?: MatrixResponse; skipped_external_changes?: string[] }>(
        'POST',
        '/api/undo',
        { txn_id: txnId },
      );
      if (res.matrix) onMatrixChange(res.matrix);
      else onMatrixChange(await apiCall<MatrixResponse>('GET', '/api/matrix'));
      if (res.undone) onNotify('已撤销这次更改');
      else onNotify(`已恢复大部分；${res.skipped_external_changes?.length ?? 0} 个文件因外部修改保留未动`);
      await load();
    } catch (err) {
      onNotify(`撤销未完成：${errorMessage(err)}`);
    } finally {
      setBusyId(null);
    }
  }

  return (
    <Modal title="最近变更" onClose={onClose} wide>
      <p className="dialog-desc">
        这里记录技能启停与切换的历史（与技能文本的版本记录分开保存）。撤销不会覆盖你后来手动改过的文件。
      </p>
      {error ? <div className="message">{error}</div> : null}
      {!items && !error ? <p className="muted">正在读取…</p> : null}
      {items && items.length === 0 ? (
        <p className="empty">还没有应用过更改。通过开关或矩阵完成的每次更改都会记录在这里。</p>
      ) : null}
      {items?.map((t) => {
        const tLabel = matrix.targets.find((x) => x.id === t.target_id)?.label || t.target_id;
        const parts: string[] = [];
        if (t.add) parts.push(`添加 ${t.add}`);
        if (t.update) parts.push(`更新 ${t.update}`);
        if (t.remove) parts.push(`移除 ${t.remove}`);
        return (
          <div className="entry" key={t.txn_id}>
            <span>
              {parts.length > 0 ? parts.join(' · ') : '无文件写入（仅记录）'}
              <small style={{ display: 'block' }}>
                {tLabel} · {formatBackupTime(t.time_utc)}
              </small>
            </span>
            {t.status === 'undone' ? (
              <small className="muted">已撤销</small>
            ) : t.can_undo ? (
              <button type="button" className="link-btn" disabled={busyId === t.txn_id} onClick={() => void undoOne(t.txn_id)}>
                {busyId === t.txn_id ? '恢复中…' : '撤销'}
              </button>
            ) : (
              <small className="muted">后续有改动</small>
            )}
          </div>
        );
      })}
    </Modal>
  );
}

export function VersionsDialog({
  name,
  onRestored,
  onClose,
}: {
  name: string;
  onRestored: (res: RestorePackageResponse, skillName: string) => void;
  onClose: () => void;
}) {
  const [pkg, setPkg] = useState<SkillPackage | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    apiCall<SkillPackage>('POST', '/api/skills/read', { name })
      .then((p) => {
        if (!cancelled) setPkg(p);
      })
      .catch((e) => {
        if (!cancelled) setErr(errorMessage(e));
      });
    return () => {
      cancelled = true;
    };
  }, [name]);

  async function restore(backupId: string) {
    setBusy(true);
    setErr(null);
    try {
      const res = await apiCall<RestorePackageResponse>('POST', '/api/skills/restore', {
        name,
        backup_id: backupId,
      });
      onRestored(res, name);
    } catch (e) {
      setErr(errorMessage(e));
      setBusy(false);
    }
  }

  return (
    <Modal title={`版本记录 · ${name}`} onClose={onClose}>
      <p className="dialog-desc">
        每次保存文本前都会自动备份当时的完整技能文件夹。恢复某个备份前会先备份当前版本，因此恢复本身也可以撤销。
      </p>
      {err ? <div className="message">{err}</div> : null}
      {!pkg && !err ? <p className="muted">正在读取备份记录…</p> : null}
      {pkg && pkg.backups.length === 0 ? (
        <div className="empty">还没有历史备份。第一次在编辑器里保存修改后，旧版本会自动出现在这里。</div>
      ) : null}
      {pkg?.backups.map((b) => (
        <div key={b.backup_id}>
          <div className="entry">
            <span>
              {formatBackupTime(b.time_utc)}
              <small style={{ display: 'block' }}>{b.note || '自动备份'}</small>
            </span>
            <button
              type="button"
              className="link-btn"
              onClick={() => setConfirmId(confirmId === b.backup_id ? null : b.backup_id)}
            >
              {confirmId === b.backup_id ? '取消' : '恢复此版本'}
            </button>
          </div>
          {confirmId === b.backup_id ? (
            <div className="message" style={{ marginTop: 8 }}>
              将把这个技能文件夹恢复到该备份时的内容（当前版本会先自动备份）。
              <div style={{ marginTop: 8 }}>
                <button type="button" className="primary" disabled={busy} onClick={() => void restore(b.backup_id)}>
                  {busy ? '正在恢复…' : '确认恢复'}
                </button>
              </div>
            </div>
          ) : null}
        </div>
      ))}
      {pkg ? (
        <p className="muted" style={{ fontSize: 13, marginTop: 16 }}>
          当前版本哈希 {pkg.snapshot.slice(0, 12)}… · 备份仅保留在本地 .organon/backups 目录。
        </p>
      ) : null}
    </Modal>
  );
}

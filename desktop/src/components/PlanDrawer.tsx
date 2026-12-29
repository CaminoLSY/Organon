import { useEffect, useMemo, useState } from 'react';
import type { PlanAction, PlanResult, PlanSummary } from '../types';
import { useEscape } from '../hooks';
import { prettyKind, targetKindTone } from '../format';
import {
  ArrowRightIcon,
  CheckIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  CloseIcon,
  CloudIcon,
  RefreshIcon,
  ShieldIcon,
  WarningIcon,
} from '../icons';

interface TargetLite {
  label: string;
  kind: string;
  cloud?: boolean;
}

interface PlanDrawerProps {
  open: boolean;
  plan: PlanResult | null;
  loading: boolean;
  applying: boolean;
  error: string | null;
  targetsById: Record<string, TargetLite>;
  onRecheck: () => void;
  onDiscard: () => void;
  onApply: () => void;
  onClose: () => void;
}

const EMPTY_SUMMARY: PlanSummary = { add: 0, update: 0, unchanged: 0, remove: 0 };

function normalizeSummary(summary: Partial<PlanSummary> | undefined): PlanSummary {
  return {
    add: Number(summary?.add ?? 0),
    update: Number(summary?.update ?? 0),
    remove: Number(summary?.remove ?? 0),
    unchanged: Number(summary?.unchanged ?? 0),
  };
}

function opMeta(op: string): { badge: string; label: string; cls: string } {
  switch (op) {
    case 'add':
      return { badge: '+', label: 'add', cls: 'op-add' };
    case 'update':
      return { badge: '~', label: 'update', cls: 'op-update' };
    case 'remove':
      return { badge: '−', label: 'remove', cls: 'op-remove' };
    default:
      return { badge: '=', label: op || 'unchanged', cls: 'op-unchanged' };
  }
}

function diffClass(kind: string): string {
  if (kind === '+') return 'diff-line diff-add';
  if (kind === '-') return 'diff-line diff-del';
  return 'diff-line diff-ctx';
}

function ActionRow({ action }: { action: PlanAction }) {
  const meta = opMeta(action.op);
  const diff = action.diff ?? [];
  const transition =
    action.entry_kind_before || action.entry_kind_after
      ? `${action.entry_kind_before ?? '—'} → ${action.entry_kind_after ?? '—'}`
      : null;
  return (
    <div className={`action-row ${action.op === 'unchanged' ? 'is-unchanged' : ''}`}>
      <div className="action-main">
        <span className={`op-badge ${meta.cls}`}>{meta.badge} {meta.label}</span>
        <span className="action-skill mono">{action.skill}</span>
        {transition ? <span className="action-transition mono">{transition}</span> : null}
        {action.reason ? <span className="action-reason">{action.reason}</span> : null}
      </div>
      {action.path ? <div className="action-path mono">{action.path}</div> : null}
      {diff.length > 0 ? (
        <pre className="diff-block" aria-label={`Diff for ${action.skill}`}>
          {diff.map((line, index) => (
            <span key={index} className={diffClass(line.kind)}>
              {(line.kind === '+' || line.kind === '-' ? line.kind : ' ') + line.text}
            </span>
          ))}
        </pre>
      ) : null}
    </div>
  );
}

function TargetGroup({
  targetId,
  actions,
  target,
  expanded,
  onToggleUnchanged,
}: {
  targetId: string;
  actions: PlanAction[];
  target: TargetLite | undefined;
  expanded: boolean;
  onToggleUnchanged: () => void;
}) {
  const changed = actions.filter((a) => a.op !== 'unchanged');
  const unchanged = actions.filter((a) => a.op === 'unchanged');
  const counts = actions.reduce(
    (acc, action) => {
      if (action.op === 'add') acc.add += 1;
      else if (action.op === 'update') acc.update += 1;
      else if (action.op === 'remove') acc.remove += 1;
      else acc.unchanged += 1;
      return acc;
    },
    { add: 0, update: 0, remove: 0, unchanged: 0 },
  );
  const label = target?.label ?? targetId;
  return (
    <section className="plan-group">
      <header className="plan-group-head">
        <div className="plan-group-title">
          <h3>{label}</h3>
          {target ? (
            <span className={`tag tag-kind ${targetKindTone(target.kind)}`}>{prettyKind(target.kind)}</span>
          ) : null}
          {target?.cloud ? (
            <span className="cloud-badge" title="Cloud export target">
              <CloudIcon size={11} />
            </span>
          ) : null}
        </div>
        <div className="plan-group-counts">
          {counts.add > 0 ? <span className="count-chip chip-add">+{counts.add}</span> : null}
          {counts.update > 0 ? <span className="count-chip chip-update">~{counts.update}</span> : null}
          {counts.remove > 0 ? <span className="count-chip chip-remove">−{counts.remove}</span> : null}
          {counts.unchanged > 0 ? <span className="count-chip chip-unchanged">={counts.unchanged}</span> : null}
        </div>
      </header>

      <div className="plan-actions">
        {changed.length === 0 && unchanged.length > 0 ? (
          <div className="plan-noop">
            <CheckIcon size={14} /> Already matches the staged selection — nothing to write on this target.
          </div>
        ) : null}
        {changed.map((action, index) => (
          <ActionRow key={`${action.op}-${action.skill}-${index}`} action={action} />
        ))}
      </div>

      {unchanged.length > 0 ? (
        <div className="plan-unchanged">
          <button type="button" className="unchanged-toggle" onClick={onToggleUnchanged} aria-expanded={expanded}>
            {expanded ? <ChevronDownIcon size={13} /> : <ChevronRightIcon size={13} />}
            {expanded ? 'Hide' : 'Show'} {unchanged.length} unchanged action{unchanged.length === 1 ? '' : 's'}
          </button>
          {expanded ? (
            <div className="plan-actions plan-actions-unchanged">
              {unchanged.map((action, index) => (
                <ActionRow key={`${action.op}-${action.skill}-${index}`} action={action} />
              ))}
            </div>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}

export function PlanDrawer({
  open,
  plan,
  loading,
  applying,
  error,
  targetsById,
  onRecheck,
  onDiscard,
  onApply,
  onClose,
}: PlanDrawerProps) {
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  useEscape(open, () => {
    if (!applying) onClose();
  });

  useEffect(() => {
    setExpanded({});
  }, [plan?.plan_id]);

  const groups = useMemo(() => {
    if (!plan) return [] as { targetId: string; actions: PlanAction[] }[];
    const order: string[] = [];
    const byTarget = new Map<string, PlanAction[]>();
    const fallbackTarget = plan.target_id ?? 'target';
    for (const action of plan.actions ?? []) {
      const targetId = action.target_id || fallbackTarget;
      if (!byTarget.has(targetId)) {
        byTarget.set(targetId, []);
        order.push(targetId);
      }
      byTarget.get(targetId)?.push(action);
    }
    return order.map((targetId) => ({ targetId, actions: byTarget.get(targetId) ?? [] }));
  }, [plan]);

  if (!open) return null;

  const summary = normalizeSummary(plan?.summary ?? EMPTY_SUMMARY);
  const safetyEntries = plan?.safety ? Object.entries(plan.safety).filter(([, value]) => value) : [];
  const safeLabel: Record<string, string> = {
    backup_on_apply: 'Backup before write',
    link_only_unlink: 'Link-safe unlink',
    snapshot_pinned: 'Snapshot pinned',
  };
  const totalChanges = summary.add + summary.update + summary.remove;
  const blocked = loading || applying;

  return (
    <div className="drawer-layer" role="presentation">
      <div
        className="drawer-backdrop"
        onMouseDown={(event) => {
          if (event.target === event.currentTarget && !applying) onClose();
        }}
      />
      <aside className="drawer" role="dialog" aria-modal="true" aria-label="Review changes">
        {loading ? (
          <div className="drawer-progress" role="progressbar" aria-label="Building plan">
            <span />
          </div>
        ) : null}
        <header className="drawer-head">
          <div>
            <div className="eyebrow">Plan preview</div>
            <h2 className="drawer-title">Review changes</h2>
            <p className="drawer-subtitle">Deterministic plan · nothing touches disk until you apply.</p>
          </div>
          <button
            type="button"
            className="btn btn-icon btn-ghost"
            onClick={onClose}
            disabled={applying}
            aria-label="Close plan preview"
          >
            <CloseIcon size={16} />
          </button>
        </header>

        {plan ? (
          <div className="drawer-chips">
            <span className="count-chip chip-add-lg">+ Add {summary.add}</span>
            <span className="count-chip chip-update-lg">~ Update {summary.update}</span>
            <span className="count-chip chip-remove-lg">− Remove {summary.remove}</span>
            <span className="count-chip chip-unchanged-lg">Unchanged {summary.unchanged}</span>
            <span className="drawer-chips-spacer" />
            {safetyEntries.map(([key]) => (
              <span key={key} className="safety-pill" title="Built-in safety guarantee of the apply engine">
                <ShieldIcon size={12} /> {safeLabel[key] ?? key.replace(/_/g, ' ')}
              </span>
            ))}
          </div>
        ) : null}

        <div className={`drawer-body ${loading && plan ? 'is-refreshing' : ''}`}>
          {!plan && loading ? (
            <div className="plan-loading" aria-live="polite">
              <div className="plan-loading-head">
                <span className="spinner" aria-hidden="true" />
                <div>
                  <strong>Building plan…</strong>
                  <p>Hashing target contents and diffing against your staged selection.</p>
                </div>
              </div>
              <div className="skeleton skeleton-block" />
              <div className="skeleton skeleton-block" style={{ height: 96 }} />
              <div className="skeleton skeleton-block" style={{ height: 96 }} />
            </div>
          ) : null}

          {!plan && error && !loading ? (
            <div className="plan-error" role="alert">
              <div className="plan-error-icon">
                <WarningIcon size={20} />
              </div>
              <h3>Could not build the plan</h3>
              <p>{error}</p>
              <div className="plan-error-actions">
                <button type="button" className="btn btn-primary" onClick={onRecheck}>
                  <RefreshIcon size={14} /> Try again
                </button>
                <button type="button" className="btn btn-ghost" onClick={onClose}>
                  Close
                </button>
              </div>
            </div>
          ) : null}

          {plan ? (
            <>
              {error ? (
                <div className="plan-inline-error" role="alert">
                  <WarningIcon size={14} /> Re-check failed: {error}
                </div>
              ) : null}

              {plan.warnings && plan.warnings.length > 0 ? (
                <div className="plan-warnings" role="note">
                  <div className="plan-warnings-title">
                    <WarningIcon size={14} /> Warnings
                  </div>
                  <ul>
                    {plan.warnings.map((warning, index) => (
                      <li key={index}>{warning}</li>
                    ))}
                  </ul>
                </div>
              ) : null}

              {groups.length === 0 ? (
                <div className="plan-empty">
                  <div className="empty-icon" aria-hidden="true">
                    <CheckIcon size={20} />
                  </div>
                  <h3>Nothing to change</h3>
                  <p>Every selected target already matches your staged selection.</p>
                </div>
              ) : (
                <div className="plan-groups">
                  {groups.map((group) => (
                    <TargetGroup
                      key={group.targetId}
                      targetId={group.targetId}
                      actions={group.actions}
                      target={targetsById[group.targetId]}
                      expanded={Boolean(expanded[group.targetId])}
                      onToggleUnchanged={() =>
                        setExpanded((prev) => ({ ...prev, [group.targetId]: !prev[group.targetId] }))
                      }
                    />
                  ))}
                </div>
              )}
            </>
          ) : null}
        </div>

        <footer className="drawer-foot">
          <div className="plan-id" title={plan?.plan_id ?? ''}>
            <span className="plan-id-label">plan_id</span>
            <code className="mono">{plan ? plan.plan_id.slice(0, 16) : '—'}</code>
          </div>
          <div className="drawer-foot-actions">
            <button type="button" className="btn btn-ghost" onClick={onRecheck} disabled={blocked || !plan}>
              <RefreshIcon size={14} className={loading && plan ? 'spin' : undefined} /> Re-check plan
            </button>
            <button type="button" className="btn btn-ghost" onClick={onDiscard} disabled={applying}>
              Discard
            </button>
            <button
              type="button"
              className="btn btn-teal"
              onClick={onApply}
              disabled={blocked || !plan}
              title={totalChanges === 0 ? 'The plan contains no changes to apply' : 'Write the plan with backup and rollback'}
            >
              {applying ? <span className="spinner spinner-sm" aria-hidden="true" /> : <CheckIcon size={14} />}
              {applying ? 'Applying…' : 'Apply changes'}
              {!applying ? <ArrowRightIcon size={14} /> : null}
            </button>
          </div>
        </footer>
      </aside>
    </div>
  );
}

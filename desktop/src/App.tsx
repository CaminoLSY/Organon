import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  apiCall,
  errorCode,
  errorMessage,
  errorStatus,
  hasSessionToken,
  isApiError,
  isTauriRuntime,
} from './api';
import type {
  AppState,
  ApplyResult,
  Collection,
  HistoryTxn,
  LinkMode,
  MatrixData,
  PlanPayload,
  PlanResult,
  SkillDetail,
  ToastItem,
  UndoResult,
} from './types';
import {
  buildPlanPayload,
  cellKey,
  effectiveOverrides,
  formatTokens,
  isMountedCell,
  summarizeStaged,
} from './format';
import { copyText, nextFrameId } from './hooks';
import { Sidebar } from './components/Sidebar';
import { TopBar } from './components/TopBar';
import { ToastHost } from './components/ToastHost';
import { ConfirmModal } from './components/Modal';
import { PlanDrawer } from './components/PlanDrawer';
import { CommandPalette, type PaletteItem } from './components/CommandPalette';
import { NewSkillModal } from './components/NewSkillModal';
import { NewCollectionModal } from './components/NewCollectionModal';
import { SkillsPage, type MatrixFilter } from './pages/SkillsPage';
import { ExportPage } from './pages/ExportPage';
import { TargetsPage } from './pages/TargetsPage';
import {
  ExportIcon,
  FileTextIcon,
  GridIcon,
  LayersIcon,
  LinkIcon,
  MoonIcon,
  RefreshIcon,
  SunIcon,
  UndoIcon,
  WarningIcon,
} from './icons';

type Theme = 'light' | 'dark';
type PageKey = 'skills' | 'export' | 'targets';

function initialTheme(): Theme {
  try {
    return window.localStorage.getItem('organon_theme') === 'dark' ? 'dark' : 'light';
  } catch {
    return 'light';
  }
}

const PAGE_META: Record<PageKey, { title: string; subtitle: string }> = {
  skills: { title: 'Skills', subtitle: 'Manage one library across every agent harness' },
  export: { title: 'Export & Cloud', subtitle: 'Compile skills for cloud apps, plugins, marketplaces and chat instructions' },
  targets: { title: 'Targets', subtitle: 'Harness targets, discovery and shared-directory topology' },
};

function LoadingView() {
  return (
    <div className="page-body loading-view" aria-busy="true" aria-label="Loading workspace">
      <div className="toolbar">
        <div className="skeleton skeleton-pill" style={{ width: 64, height: 30 }} />
        <div className="skeleton skeleton-pill" style={{ width: 92, height: 30 }} />
        <div className="skeleton skeleton-pill" style={{ width: 104, height: 30 }} />
        <div className="toolbar-spacer" />
        <div className="skeleton skeleton-pill" style={{ width: 200, height: 34 }} />
        <div className="skeleton skeleton-pill" style={{ width: 110, height: 34 }} />
      </div>
      <div className="skills-layout">
        <div className="matrix-pane">
          <div className="matrix-card">
            <div className="skeleton-table">
              <div className="skeleton-table-head">
                <div className="skeleton skeleton-line" style={{ width: 140, height: 14 }} />
                <div className="skeleton skeleton-line" style={{ width: 70, height: 34 }} />
                <div className="skeleton skeleton-line" style={{ width: 70, height: 34 }} />
                <div className="skeleton skeleton-line" style={{ width: 70, height: 34 }} />
              </div>
              {[0, 1, 2, 3].map((row) => (
                <div key={row} className="skeleton-table-row">
                  <div className="skeleton-row-skill">
                    <div className="skeleton skeleton-line" style={{ width: 130, height: 14 }} />
                    <div className="skeleton skeleton-line" style={{ width: 210, height: 10 }} />
                  </div>
                  <div className="skeleton skeleton-cell" />
                  <div className="skeleton skeleton-cell" />
                  <div className="skeleton skeleton-cell" />
                </div>
              ))}
            </div>
          </div>
        </div>
        <div className="inspector inspector-skeleton">
          <div className="skeleton skeleton-line" style={{ width: 64, height: 10 }} />
          <div className="skeleton skeleton-line" style={{ width: 170, height: 22, marginTop: 14 }} />
          <div className="skeleton skeleton-line" style={{ width: '100%', height: 12, marginTop: 12 }} />
          <div className="skeleton skeleton-line" style={{ width: '80%', height: 12, marginTop: 8 }} />
          <div className="skeleton skeleton-block" style={{ height: 74, marginTop: 20 }} />
          <div className="skeleton skeleton-line" style={{ width: 90, height: 12, marginTop: 24 }} />
          <div className="skeleton skeleton-block" style={{ height: 112, marginTop: 12 }} />
          <div className="skeleton skeleton-line" style={{ width: 110, height: 12, marginTop: 24 }} />
          <div className="skeleton skeleton-block" style={{ height: 140, marginTop: 12 }} />
        </div>
      </div>
      <div className="loading-caption">
        <span className="spinner spinner-sm" aria-hidden="true" /> Reading library and target matrix…
      </div>
    </div>
  );
}

function ErrorView({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const status = errorStatus(error);
  const code = errorCode(error);
  const browserWithoutToken = !isTauriRuntime() && !hasSessionToken();
  const showTokenHint = !isTauriRuntime() && (status === 401 || browserWithoutToken);
  return (
    <div className="page-body error-view-wrap">
      <div className="card error-view" role="alert">
        <div className="error-icon" aria-hidden="true">
          <WarningIcon size={24} />
        </div>
        <h2 className="error-title">Couldn&apos;t reach the Organon core</h2>
        <p className="error-message">{errorMessage(error)}</p>
        {showTokenHint ? (
          <div className="error-hint">
            <strong>Session token missing or expired</strong> — reopen the URL printed by <code className="mono">organon ui</code>.
          </div>
        ) : null}
        <div className="error-meta mono">
          {code}
          {status ? ` · status ${status}` : ''}
        </div>
        <button type="button" className="btn btn-primary" onClick={onRetry}>
          <RefreshIcon size={14} /> Retry
        </button>
      </div>
    </div>
  );
}

export default function App() {
  const [theme, setTheme] = useState<Theme>(initialTheme);
  const [page, setPage] = useState<PageKey>('skills');
  const [activeCollection, setActiveCollection] = useState<string | null>(null);

  const [state, setState] = useState<AppState | null>(null);
  const [matrix, setMatrix] = useState<MatrixData | null>(null);
  const [history, setHistory] = useState<HistoryTxn[]>([]);
  const [booting, setBooting] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [loadError, setLoadError] = useState<unknown>(null);

  const [selectedSkill, setSelectedSkill] = useState<string | null>(null);
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [detail, setDetail] = useState<SkillDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [detailNonce, setDetailNonce] = useState(0);

  const [filter, setFilter] = useState<MatrixFilter>('all');
  const [search, setSearch] = useState('');
  const [showCloud, setShowCloud] = useState(true);
  const searchInputRef = useRef<HTMLInputElement | null>(null);

  const [linkMode, setLinkMode] = useState<LinkMode>('auto');
  const [pendingCells, setPendingCells] = useState<Record<string, boolean>>({});
  const [collectionTargetId, setCollectionTargetId] = useState('');

  const [planOpen, setPlanOpen] = useState(false);
  const [plan, setPlan] = useState<PlanResult | null>(null);
  const [planPayload, setPlanPayload] = useState<PlanPayload | null>(null);
  const [planLoading, setPlanLoading] = useState(false);
  const [planApplying, setPlanApplying] = useState(false);
  const [planError, setPlanError] = useState<string | null>(null);

  const [paletteOpen, setPaletteOpen] = useState(false);
  const [newSkillOpen, setNewSkillOpen] = useState(false);
  const [newCollectionOpen, setNewCollectionOpen] = useState(false);
  const [confirmDiscardOpen, setConfirmDiscardOpen] = useState(false);
  const [deleteCollectionName, setDeleteCollectionName] = useState<string | null>(null);
  const [deleteCollectionBusy, setDeleteCollectionBusy] = useState(false);

  const [exportPrefill, setExportPrefill] = useState<{ skills: string[] | null; nonce: number }>({
    skills: null,
    nonce: 0,
  });

  const [toasts, setToasts] = useState<ToastItem[]>([]);

  // ---- toasts -------------------------------------------------------------
  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((toast) => toast.id !== id));
  }, []);

  const pushToast = useCallback((toast: Omit<ToastItem, 'id'>) => {
    const item: ToastItem = { ...toast, id: nextFrameId() };
    setToasts((prev) => [...prev, item].slice(-4));
  }, []);

  const handleCopy = useCallback(
    (text: string, label: string) => {
      void copyText(text).then((ok) => {
        if (ok) pushToast({ kind: 'success', title: label });
        else pushToast({ kind: 'error', title: 'Copy failed', message: 'Clipboard is unavailable in this context.' });
      });
    },
    [pushToast],
  );

  // ---- theme --------------------------------------------------------------
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    try {
      window.localStorage.setItem('organon_theme', theme);
    } catch {
      /* ignore persistence failures */
    }
  }, [theme]);

  // ---- data loading -------------------------------------------------------
  const fetchHistory = useCallback(async () => {
    try {
      const res = await apiCall<{ transactions?: HistoryTxn[] }>('GET', '/api/history');
      setHistory(Array.isArray(res?.transactions) ? res.transactions : []);
    } catch {
      setHistory([]);
    }
  }, []);

  const loadAll = useCallback(
    async (mode: 'boot' | 'refresh' | 'silent' = 'boot'): Promise<boolean> => {
      if (mode === 'boot') setBooting(true);
      if (mode === 'refresh') setRefreshing(true);
      try {
        const [st, mx] = await Promise.all([
          apiCall<AppState>('GET', '/api/state'),
          apiCall<MatrixData>('GET', '/api/matrix'),
        ]);
        setState(st);
        setMatrix(mx);
        setLoadError(null);
        setSelectedSkill((prev) => {
          const exists =
            prev &&
            ((mx.matrix_rows ?? []).some((row) => row.name === prev) ||
              (mx.library ?? []).some((skill) => skill.name === prev));
          if (exists) return prev;
          return mx.library?.[0]?.name ?? mx.matrix_rows?.[0]?.name ?? null;
        });
        setCollectionTargetId((prev) => {
          const targets = st.targets ?? [];
          if (prev && targets.some((t) => t.id === prev)) return prev;
          return targets.find((t) => !t.cloud)?.id ?? targets[0]?.id ?? '';
        });
        void fetchHistory();
        return true;
      } catch (err) {
        setLoadError(err);
        return false;
      } finally {
        setBooting(false);
        setRefreshing(false);
      }
    },
    [fetchHistory],
  );

  useEffect(() => {
    void loadAll('boot');
  }, [loadAll]);

  const fetchStateOnly = useCallback(async () => {
    try {
      const st = await apiCall<AppState>('GET', '/api/state');
      setState(st);
    } catch {
      /* non-fatal background refresh */
    }
  }, []);

  const reloadMatrixOnly = useCallback(async () => {
    try {
      const mx = await apiCall<MatrixData>('GET', '/api/matrix');
      setMatrix(mx);
    } catch (err) {
      pushToast({ kind: 'error', title: 'Could not reload the matrix', message: errorMessage(err) });
    }
  }, [pushToast]);

  // ---- skill detail -------------------------------------------------------
  useEffect(() => {
    if (!selectedSkill) {
      setDetail(null);
      setDetailError(null);
      setDetailLoading(false);
      return;
    }
    let cancelled = false;
    setDetail((prev) => (prev && prev.name === selectedSkill ? prev : null));
    setDetailLoading(true);
    setDetailError(null);
    apiCall<SkillDetail>('POST', '/api/skill-detail', { name: selectedSkill })
      .then((res) => {
        if (!cancelled) setDetail(res);
      })
      .catch((err) => {
        if (!cancelled) {
          setDetail(null);
          setDetailError(errorMessage(err));
        }
      })
      .finally(() => {
        if (!cancelled) setDetailLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedSkill, detailNonce]);

  // ---- derived ------------------------------------------------------------
  const library = useMemo(() => matrix?.library ?? [], [matrix]);
  const libraryNames = useMemo(() => library.map((skill) => skill.name), [library]);
  const targets = useMemo(() => matrix?.targets ?? [], [matrix]);
  const staged = useMemo(() => summarizeStaged(pendingCells, matrix), [pendingCells, matrix]);

  const stagedOnSkills = useMemo(() => {
    const names: string[] = [];
    for (const entry of effectiveOverrides(pendingCells, matrix)) {
      if (entry.desired && entry.inLibrary && !names.includes(entry.skill)) names.push(entry.skill);
    }
    return names;
  }, [pendingCells, matrix]);

  const targetsById = useMemo(() => {
    const map: Record<string, { label: string; kind: string; cloud?: boolean }> = {};
    for (const target of targets) map[target.id] = { label: target.label, kind: target.kind, cloud: target.cloud };
    return map;
  }, [targets]);

  // ---- staging ------------------------------------------------------------
  const toggleCell = useCallback(
    (targetId: string, skillName: string) => {
      if (!matrix) return;
      const row = (matrix.matrix_rows ?? []).find((r) => r.name === skillName);
      if (!row) return;
      const base = isMountedCell(row.per_target[targetId]);
      const key = cellKey(targetId, skillName);
      setPendingCells((prev) => {
        const next = { ...prev };
        const current = key in next ? next[key] : base;
        const desired = !current;
        if (desired === base) delete next[key];
        else next[key] = desired;
        return next;
      });
    },
    [matrix],
  );

  const toggleCellInPalette = useCallback(
    (targetId: string, skillName: string) => {
      toggleCell(targetId, skillName);
    },
    [toggleCell],
  );

  const applyOverrides = useCallback(
    (entries: { targetId: string; skill: string; desired: boolean }[]) => {
      if (!matrix) return;
      setPendingCells((prev) => {
        const next = { ...prev };
        for (const entry of entries) {
          const row = (matrix.matrix_rows ?? []).find((r) => r.name === entry.skill);
          if (!row) continue;
          const base = isMountedCell(row.per_target[entry.targetId]);
          const key = cellKey(entry.targetId, entry.skill);
          if (entry.desired === base) delete next[key];
          else next[key] = entry.desired;
        }
        return next;
      });
    },
    [matrix],
  );

  const handleInstallAllLocal = useCallback(
    (skillName: string) => {
      const local = targets.filter((target) => !target.cloud);
      if (local.length === 0) {
        pushToast({ kind: 'info', title: 'No local harness targets', message: 'Add or discover a local target first.' });
        return;
      }
      const row = (matrix?.matrix_rows ?? []).find((r) => r.name === skillName);
      if (!row) return;
      const entries = local.map((target) => ({ targetId: target.id, skill: skillName, desired: true }));
      const newlyStaged = local.filter((target) => {
        const key = cellKey(target.id, skillName);
        const current = key in pendingCells ? pendingCells[key] : isMountedCell(row.per_target[target.id]);
        const base = isMountedCell(row.per_target[target.id]);
        return !(current === true && base === true);
      }).length;
      applyOverrides(entries);
      if (newlyStaged > 0) {
        pushToast({
          kind: 'success',
          title: `Staged on ${newlyStaged} harness${newlyStaged === 1 ? '' : 'es'} — click Preview changes`,
          message: `${skillName} will be installed on ${local.length} local target${local.length === 1 ? '' : 's'} once applied.`,
        });
      } else {
        pushToast({ kind: 'info', title: `${skillName} is already active on every local harness` });
      }
    },
    [applyOverrides, matrix, pendingCells, pushToast, targets],
  );

  const handleTurnOffEverywhere = useCallback(
    (skillName: string) => {
      const row = (matrix?.matrix_rows ?? []).find((r) => r.name === skillName);
      if (!row) return;
      const entries = targets
        .filter((target) => isMountedCell(row.per_target[target.id]))
        .map((target) => ({ targetId: target.id, skill: skillName, desired: false }));
      if (entries.length === 0) {
        // Remove any staged installs so the skill stays off.
        setPendingCells((prev) => {
          const next = { ...prev };
          for (const target of targets) {
            const key = cellKey(target.id, skillName);
            if (key in next) delete next[key];
          }
          return next;
        });
        pushToast({ kind: 'info', title: `${skillName} is not installed on any target` });
        return;
      }
      applyOverrides(entries);
      pushToast({
        kind: 'success',
        title: `Staged removal on ${entries.length} target${entries.length === 1 ? '' : 's'} — click Preview changes`,
        message: `${skillName} stays in your library; only the mounted copies are removed.`,
      });
    },
    [applyOverrides, matrix, pushToast, targets],
  );

  const stageCollection = useCallback(
    (collection: Collection, targetId?: string) => {
      if (!matrix) return;
      const target =
        matrix.targets.find((t) => t.id === targetId) ??
        matrix.targets.find((t) => t.id === collectionTargetId) ??
        matrix.targets.find((t) => !t.cloud) ??
        matrix.targets[0];
      if (!target) {
        pushToast({ kind: 'warning', title: 'No targets configured', message: 'Add a target before loading a collection.' });
        return;
      }
      setCollectionTargetId(target.id);
      setPendingCells((prev) => {
        const next = { ...prev };
        for (const row of matrix.matrix_rows ?? []) {
          if (!row.in_library) continue;
          const base = isMountedCell(row.per_target[target.id]);
          const desired = collection.skills.includes(row.name);
          const key = cellKey(target.id, row.name);
          if (desired === base) delete next[key];
          else next[key] = desired;
        }
        return next;
      });
      setPage('skills');
      pushToast({
        kind: 'success',
        title: 'Collection loaded into staged changes — Preview to review',
        message: `${collection.name} → ${target.label}`,
      });
    },
    [collectionTargetId, matrix, pushToast],
  );

  const clearStaged = useCallback(() => {
    setPendingCells({});
    setPlanOpen(false);
    setPlan(null);
    setPlanPayload(null);
    setPlanError(null);
  }, []);

  const doDiscardStaged = useCallback(() => {
    clearStaged();
    setConfirmDiscardOpen(false);
    pushToast({ kind: 'info', title: 'Staged changes discarded' });
  }, [clearStaged, pushToast]);

  const requestDiscardStaged = useCallback(
    (force = false) => {
      if (staged.total === 0) return;
      if (!force && staged.total >= 3) {
        setConfirmDiscardOpen(true);
        return;
      }
      doDiscardStaged();
    },
    [doDiscardStaged, staged.total],
  );

  // ---- plan / apply / undo ------------------------------------------------
  const runPlan = useCallback(
    async (payloadOverride?: PlanPayload) => {
      if (!matrix) return;
      const payload = payloadOverride ?? buildPlanPayload(pendingCells, matrix, linkMode);
      if (!payload.changes.length) {
        pushToast({ kind: 'info', title: 'Nothing staged', message: 'Toggle a matrix cell to stage a change first.' });
        return;
      }
      setPlanPayload(payload);
      setPlanOpen(true);
      setPlanLoading(true);
      setPlanError(null);
      try {
        const res = await apiCall<PlanResult>('POST', '/api/plan', payload);
        setPlan(res);
      } catch (err) {
        setPlan(null);
        setPlanError(errorMessage(err));
      } finally {
        setPlanLoading(false);
      }
    },
    [linkMode, matrix, pendingCells, pushToast],
  );

  const undoTransaction = useCallback(
    async (txnId: string) => {
      try {
        const res = await apiCall<UndoResult>('POST', '/api/undo', { txn_id: txnId });
        if (res.matrix) setMatrix(res.matrix);
        else await reloadMatrixOnly();
        setPendingCells({});
        const skipped = res.skipped_external_changes ?? [];
        if (res.undone === false) {
          pushToast({
            kind: res.partial || skipped.length > 0 ? 'warning' : 'info',
            title: res.partial ? 'Undo finished partially' : 'Undo skipped',
            message: skipped.length
              ? `Externally modified files were left untouched: ${skipped.join(', ')}`
              : 'Nothing could be restored safely.',
          });
        } else {
          pushToast({
            kind: 'success',
            title: `Undid transaction — restored ${res.restored ?? 0} item${(res.restored ?? 0) === 1 ? '' : 's'}`,
            message: skipped.length ? `Externally modified, skipped: ${skipped.join(', ')}` : undefined,
          });
        }
        setDetailNonce((n) => n + 1);
        void fetchHistory();
        void fetchStateOnly();
      } catch (err) {
        pushToast({ kind: 'error', title: 'Undo failed', message: errorMessage(err) });
      }
    },
    [fetchHistory, fetchStateOnly, pushToast, reloadMatrixOnly],
  );

  const applyChanges = useCallback(async () => {
    if (!plan || !planPayload) return;
    setPlanApplying(true);
    setPlanError(null);
    try {
      const selection = plan.selection ?? planPayload;
      const res = await apiCall<ApplyResult>('POST', '/api/apply', {
        selection,
        expected_plan_id: plan.plan_id,
      });
      if (res.matrix) setMatrix(res.matrix);
      else await reloadMatrixOnly();
      setPendingCells({});
      setPlanOpen(false);
      setPlan(null);
      setPlanPayload(null);
      const add = Number(res.applied?.add ?? 0);
      const update = Number(res.applied?.update ?? 0);
      const remove = Number(res.applied?.remove ?? 0);
      const total = add + update + remove;
      const summary = `+${add} add · ~${update} update · −${remove} remove`;
      const txnId = String(res.txn_id ?? '');
      pushToast({
        kind: 'success',
        title: `Applied ${total} change${total === 1 ? '' : 's'}`,
        message: res.receipt_sha256
          ? `${summary} · receipt sha ${String(res.receipt_sha256).slice(0, 16)}`
          : summary,
        action: txnId ? { label: 'Undo', onClick: () => void undoTransaction(txnId) } : undefined,
      });
      setDetailNonce((n) => n + 1);
      void fetchHistory();
      void fetchStateOnly();
    } catch (err) {
      const stale = isApiError(err) && (errorStatus(err) === 409 || errorCode(err) === 'stale_plan');
      if (stale) {
        pushToast({
          kind: 'warning',
          title: 'A target changed since preview — refreshing plan…',
          message: 'Nothing was applied. Review the refreshed plan before applying again.',
        });
        await runPlan();
      } else {
        pushToast({ kind: 'error', title: 'Apply failed', message: errorMessage(err) });
      }
    } finally {
      setPlanApplying(false);
    }
  }, [fetchHistory, fetchStateOnly, plan, planPayload, pushToast, reloadMatrixOnly, runPlan, undoTransaction]);

  // ---- navigation & misc handlers ----------------------------------------
  const navigate = useCallback((next: PageKey) => {
    setPage(next);
    if (next !== 'skills') setActiveCollection(null);
  }, []);

  const openCollection = useCallback((name: string) => {
    setPage('skills');
    setActiveCollection(name);
    setFilter('all');
    setSearch('');
  }, []);

  const openExportWith = useCallback((skills: string[] | null) => {
    setExportPrefill((prev) => ({ skills, nonce: prev.nonce + 1 }));
    setPage('export');
    setActiveCollection(null);
  }, []);

  const handleSelectSkill = useCallback((skill: string) => {
    setSelectedSkill(skill);
    setInspectorOpen(true);
  }, []);

  const handleRescan = useCallback(async () => {
    const ok = await loadAll('refresh');
    if (ok) {
      pushToast({ kind: 'success', title: 'Rescanned', message: 'State and matrix reloaded from disk.' });
      setDetailNonce((n) => n + 1);
      void fetchHistory();
    } else {
      pushToast({ kind: 'error', title: 'Rescan failed', message: 'Could not reload state from the core — see the banner for details.' });
    }
  }, [fetchHistory, loadAll, pushToast]);

  const handleSkillCreated = useCallback(
    async (name: string) => {
      pushToast({ kind: 'success', title: `Skill “${name}” created`, message: 'SKILL.md package written to the library.' });
      setPage('skills');
      setActiveCollection(null);
      setFilter('all');
      setSearch('');
      await loadAll('silent');
      setSelectedSkill(name);
      setInspectorOpen(true);
      setDetailNonce((n) => n + 1);
    },
    [loadAll, pushToast],
  );

  const handleCollectionSaved = useCallback(
    (collections: Collection[], name: string) => {
      setState((prev) => (prev ? { ...prev, collections } : prev));
      pushToast({
        kind: 'success',
        title: `Collection “${name}” saved`,
        message: `${collections.length} collection${collections.length === 1 ? '' : 's'} available in the sidebar.`,
      });
    },
    [pushToast],
  );

  const confirmDeleteCollection = useCallback(async () => {
    if (!deleteCollectionName) return;
    setDeleteCollectionBusy(true);
    try {
      const res = await apiCall<{ collections?: Collection[] }>('POST', '/api/collections/delete', {
        name: deleteCollectionName,
      });
      const collections = Array.isArray(res?.collections) ? res.collections : [];
      setState((prev) => (prev ? { ...prev, collections } : prev));
      if (activeCollection === deleteCollectionName) setActiveCollection(null);
      pushToast({
        kind: 'success',
        title: `Collection “${deleteCollectionName}” deleted`,
        message: 'Library skills were not touched.',
      });
      setDeleteCollectionName(null);
    } catch (err) {
      pushToast({ kind: 'error', title: 'Could not delete collection', message: errorMessage(err) });
    } finally {
      setDeleteCollectionBusy(false);
    }
  }, [activeCollection, deleteCollectionName, pushToast]);

  // ---- global shortcuts ---------------------------------------------------
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setPaletteOpen((open) => !open);
        return;
      }
      if (event.key === '/' && !event.metaKey && !event.ctrlKey && !event.altKey) {
        const target = event.target as HTMLElement | null;
        const tag = target?.tagName?.toLowerCase();
        if (tag === 'input' || tag === 'textarea' || tag === 'select' || target?.isContentEditable) return;
        if (page !== 'skills') return;
        if (paletteOpen || planOpen || newSkillOpen || newCollectionOpen) return;
        event.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [newCollectionOpen, newSkillOpen, page, paletteOpen, planOpen]);

  // Escape on a palette-less state: close the inspector sheet if nothing else is open is
  // handled per-overlay via useEscape; nothing global needed here.

  // ---- palette items ------------------------------------------------------
  const paletteItems: PaletteItem[] = [];
  if (state && matrix) {
    const undoable = history.find((txn) => txn.can_undo);
    paletteItems.push(
      {
        id: 'go-skills',
        group: 'Actions',
        title: 'Go to Skills matrix',
        subtitle: 'One library across every harness',
        keywords: 'skills matrix library home',
        icon: <LayersIcon size={15} />,
        run: () => {
          setActiveCollection(null);
          setPage('skills');
        },
      },
      {
        id: 'go-export',
        group: 'Actions',
        title: 'Go to Export & Cloud',
        subtitle: 'ZIP packages, plugins, marketplaces, markdown',
        keywords: 'export cloud zip plugin marketplace markdown git publish',
        icon: <ExportIcon size={15} />,
        run: () => setPage('export'),
      },
      {
        id: 'go-targets',
        group: 'Actions',
        title: 'Go to Targets',
        subtitle: 'Harness targets, discovery, shared directories',
        keywords: 'targets harness discover shared topology',
        icon: <GridIcon size={15} />,
        run: () => setPage('targets'),
      },
    );
    if (staged.total > 0) {
      paletteItems.push(
        {
          id: 'staged-preview',
          group: 'Actions',
          title: 'Preview staged changes',
          subtitle: `${staged.total} staged across ${staged.targetIds.length} target${staged.targetIds.length === 1 ? '' : 's'}`,
          keywords: 'plan review preview apply staged',
          icon: <FileTextIcon size={15} />,
          run: () => {
            setPage('skills');
            void runPlan();
          },
        },
        {
          id: 'staged-discard',
          group: 'Actions',
          title: 'Discard staged changes',
          subtitle: 'Clear every staged cell toggle',
          keywords: 'discard clear reset staged',
          icon: <UndoIcon size={15} />,
          run: () => {
            clearStaged();
            pushToast({ kind: 'info', title: 'Staged changes discarded' });
          },
        },
      );
    }
    if (undoable) {
      paletteItems.push({
        id: 'undo-last',
        group: 'Actions',
        title: 'Undo last transaction',
        subtitle: `${undoable.txn_id.slice(0, 12)}${undoable.target_id ? ` on ${targetsById[undoable.target_id]?.label ?? undoable.target_id}` : ''}`,
        keywords: 'undo rollback revert transaction history',
        icon: <UndoIcon size={15} />,
        run: () => void undoTransaction(undoable.txn_id),
      });
    }
    paletteItems.push(
      {
        id: 'toggle-theme',
        group: 'Actions',
        title: `Switch to ${theme === 'dark' ? 'light' : 'dark'} theme`,
        subtitle: 'Toggle appearance',
        keywords: 'theme dark light appearance toggle mode',
        icon: theme === 'dark' ? <SunIcon size={15} /> : <MoonIcon size={15} />,
        run: () => setTheme((prev) => (prev === 'dark' ? 'light' : 'dark')),
      },
      {
        id: 'export-selected-zips',
        group: 'Actions',
        title: 'Export selected to Skill ZIPs',
        subtitle: 'Open Export & Cloud with library skills selected',
        keywords: 'export zip skill selected download package',
        icon: <ExportIcon size={15} />,
        run: () => openExportWith(libraryNames),
      },
    );

    for (const skill of library) {
      paletteItems.push({
        id: `skill-${skill.name}`,
        group: 'Skills',
        title: `Select skill ${skill.name}`,
        subtitle: `~${formatTokens(skill.est_tokens)} tok · open in inspector`,
        keywords: `${skill.name} ${skill.description ?? ''}`,
        icon: <FileTextIcon size={15} />,
        run: () => {
          setPage('skills');
          setActiveCollection(null);
          setSelectedSkill(skill.name);
          setInspectorOpen(true);
        },
      });
    }

    for (const collection of state.collections ?? []) {
      paletteItems.push({
        id: `collection-${collection.name}`,
        group: 'Collections',
        title: `Load collection ${collection.name}`,
        subtitle: `Stage ${collection.skills.length} skill${collection.skills.length === 1 ? '' : 's'} on ${
          targetsById[collectionTargetId]?.label ?? targets.find((t) => !t.cloud)?.label ?? 'first target'
        }`,
        keywords: `${collection.name} ${collection.description ?? ''} collection profile`,
        icon: <LayersIcon size={15} />,
        run: () => stageCollection(collection, collectionTargetId || undefined),
      });
    }

    for (const skill of library) {
      const row = (matrix.matrix_rows ?? []).find((r) => r.name === skill.name);
      if (!row) continue;
      for (const target of targets) {
        const key = cellKey(target.id, skill.name);
        const base = isMountedCell(row.per_target[target.id]);
        const desired = key in pendingCells ? pendingCells[key] : base;
        if (desired === base) {
          paletteItems.push({
            id: `toggle-${target.id}-${skill.name}`,
            group: 'Stage cell toggle',
            title: `Toggle ${skill.name} on ${target.label}`,
            subtitle: base ? 'Active → stages turn off' : 'Not installed → stages install',
            keywords: `${skill.name} ${target.label} ${target.id} toggle stage install remove ${target.cloud ? 'cloud' : 'local'}`,
            icon: <LinkIcon size={15} />,
            run: () => {
              setPage('skills');
              toggleCellInPalette(target.id, skill.name);
            },
          });
        }
      }
    }
  }

  // ---- render -------------------------------------------------------------
  const meta = PAGE_META[page];
  const libraryLabel = state?.library_label ?? 'library';

  return (
    <div className="app">
      <Sidebar
        page={page}
        state={state}
        matrix={matrix}
        activeCollection={activeCollection}
        onNavigate={(next) => {
          navigate(next);
        }}
        onOpenCollection={openCollection}
        onNewCollection={() => setNewCollectionOpen(true)}
        onOpenPalette={() => setPaletteOpen(true)}
      />

      <div className="main">
        <TopBar
          title={meta.title}
          subtitle={meta.subtitle}
          theme={theme}
          onToggleTheme={() => setTheme((prev) => (prev === 'dark' ? 'light' : 'dark'))}
          refreshing={refreshing}
          onRescan={() => void handleRescan()}
          state={state}
        />

        {loadError && state && matrix ? (
          <div className="global-banner" role="alert">
            <WarningIcon size={14} />
            <span>
              Refresh failed: {errorMessage(loadError)}. Showing the last loaded workspace.
            </span>
            <button type="button" className="link-btn" onClick={() => void loadAll('refresh')}>
              Retry
            </button>
          </div>
        ) : null}

        {booting && !matrix && !state ? <LoadingView /> : null}

        {!booting && loadError && !state && !matrix ? (
          <ErrorView error={loadError} onRetry={() => void loadAll('boot')} />
        ) : null}

        {state && matrix && page === 'skills' ? (
          <SkillsPage
            state={state}
            matrix={matrix}
            filter={filter}
            onFilterChange={setFilter}
            search={search}
            onSearchChange={setSearch}
            searchInputRef={searchInputRef}
            showCloud={showCloud}
            onToggleShowCloud={() => setShowCloud((v) => !v)}
            activeCollection={activeCollection}
            onClearCollection={() => setActiveCollection(null)}
            onDeleteCollection={(name) => setDeleteCollectionName(name)}
            selectedSkill={selectedSkill}
            onSelectSkill={handleSelectSkill}
            onCloseInspector={() => setInspectorOpen(false)}
            inspectorOpen={inspectorOpen}
            onToggleInspector={() => setInspectorOpen(true)}
            detail={detail}
            detailLoading={detailLoading}
            detailError={detailError}
            onRetryDetail={() => setDetailNonce((n) => n + 1)}
            pendingCells={pendingCells}
            onToggleCell={toggleCell}
            linkMode={linkMode}
            onChangeLinkMode={setLinkMode}
            staged={staged}
            onDiscardStaged={() => requestDiscardStaged(false)}
            onPreview={() => void runPlan()}
            previewBusy={planLoading && planOpen}
            onNewSkill={() => setNewSkillOpen(true)}
            collectionTargetId={collectionTargetId}
            onCollectionTargetChange={setCollectionTargetId}
            onStageCollection={stageCollection}
            onInstallAllLocal={handleInstallAllLocal}
            onTurnOffEverywhere={handleTurnOffEverywhere}
            onExportZip={(skill) => openExportWith([skill])}
            onCopy={handleCopy}
          />
        ) : null}

        {state && matrix && page === 'export' ? (
          <ExportPage
            state={state}
            library={library}
            prefillSkills={exportPrefill.skills}
            prefillNonce={exportPrefill.nonce}
            onCopy={handleCopy}
            pushToast={pushToast}
          />
        ) : null}

        {state && matrix && page === 'targets' ? (
          <TargetsPage
            state={state}
            matrix={matrix}
            pushToast={pushToast}
            onRefresh={async () => {
              await loadAll('silent');
              setDetailNonce((n) => n + 1);
            }}
            onCopy={handleCopy}
          />
        ) : null}
      </div>

      <PlanDrawer
        open={planOpen}
        plan={plan}
        loading={planLoading}
        applying={planApplying}
        error={planError}
        targetsById={targetsById}
        onRecheck={() => void runPlan()}
        onDiscard={doDiscardStaged}
        onApply={() => void applyChanges()}
        onClose={() => {
          if (!planApplying) setPlanOpen(false);
        }}
      />

      <CommandPalette open={paletteOpen} items={paletteItems} onClose={() => setPaletteOpen(false)} />

      <NewSkillModal
        open={newSkillOpen}
        libraryLabel={libraryLabel}
        onClose={() => setNewSkillOpen(false)}
        onCreated={(name) => void handleSkillCreated(name)}
      />

      <NewCollectionModal
        open={newCollectionOpen}
        librarySkills={libraryNames}
        defaultSkills={stagedOnSkills.length > 0 ? stagedOnSkills : libraryNames}
        onClose={() => setNewCollectionOpen(false)}
        onSaved={handleCollectionSaved}
      />

      <ConfirmModal
        open={confirmDiscardOpen}
        title="Discard staged changes?"
        danger
        confirmLabel="Discard changes"
        onClose={() => setConfirmDiscardOpen(false)}
        onConfirm={doDiscardStaged}
        body={
          <div className="confirm-text">
            <p>
              <strong>
                {staged.total} staged change{staged.total === 1 ? '' : 's'}
              </strong>{' '}
              across {staged.targetIds.length} target{staged.targetIds.length === 1 ? '' : 's'} will be cleared.
            </p>
            <p className="confirm-emphasis">Nothing has been written to disk yet — discarding only resets the preview.</p>
          </div>
        }
      />

      <ConfirmModal
        open={deleteCollectionName !== null}
        title="Delete collection?"
        danger
        busy={deleteCollectionBusy}
        confirmLabel="Delete collection"
        onClose={() => {
          if (!deleteCollectionBusy) setDeleteCollectionName(null);
        }}
        onConfirm={() => void confirmDeleteCollection()}
        body={
          <div className="confirm-text">
            <p>
              <strong>{deleteCollectionName}</strong> will be removed from your workspace collections.
            </p>
            <p className="confirm-emphasis">Library skills are never deleted — only the saved grouping is removed.</p>
          </div>
        }
      />

      <ToastHost toasts={toasts} onDismiss={dismissToast} lifted={staged.total > 0 && page === 'skills'} />
    </div>
  );
}

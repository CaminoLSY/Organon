import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { apiCall, errorCode, errorMessage, errorStatus } from './api';
import { DetailDrawer } from './DetailDrawer';
import {
  ExportDialog,
  NewCollectionDialog,
  NewSkillDialog,
  SearchDialog,
  TargetsDialog,
} from './Dialogs';
import { EditorPage, type EditorHandle } from './EditorPage';
import { HistoryDialog, VersionsDialog } from './HistoryDialogs';
import { PreviewDialog } from './PreviewDialog';
import { SettingsDialog } from './SettingsDialog';
import { Modal, Switch } from './components';
import { CellContent, cellTooltipText, CoverageBar, HelpDot, MatrixLegend } from './visuals';
import { BrandMark, Icon, skillIcon } from './icons';
import {
  baseEnabledInGroup,
  buildStorageGroups,
  cellMounted,
  loadAliases,
  loadFavorites,
  loadPrefs,
  saveAliases,
  saveFavorites,
  savePrefs,
  type StorageGroup,
  type UiPrefs,
} from './model';
import type {
  ApplyResponse,
  MatrixResponse,
  PlanResponse,
  RestorePackageResponse,
  SkillPackage,
  StateResponse,
  ToggleResponse,
  UndoResponse,
} from './types';

type ModalState =
  | { type: 'preview' }
  | { type: 'new-skill' }
  | { type: 'collection' }
  | { type: 'export'; initialSkill?: string }
  | { type: 'targets' }
  | { type: 'search' }
  | { type: 'settings' }
  | { type: 'history' }
  | { type: 'versions'; name: string }
  | { type: 'unsaved'; action: () => void };

type ToastUndo =
  | { kind: 'switch'; txnId: string }
  | { kind: 'skill'; backupId: string; name: string };

interface ToastState {
  id: number;
  text: string;
  undo?: ToastUndo;
}

export default function App() {
  const [state, setState] = useState<StateResponse | null>(null);
  const [matrix, setMatrix] = useState<MatrixResponse | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [prefs, setPrefs] = useState<UiPrefs>(loadPrefs);
  const [systemDark, setSystemDark] = useState<boolean>(() => {
    try {
      return window.matchMedia('(prefers-color-scheme: dark)').matches;
    } catch {
      return false;
    }
  });
  const dark = prefs.themeMode === 'system' ? systemDark : prefs.themeMode === 'dark';
  const view = prefs.defaultView;

  const [section, setSection] = useState<string>('library');
  const [appTab, setAppTab] = useState<number>(0);
  const [libTab, setLibTab] = useState<number>(0);
  const [targetFilter, setTargetFilter] = useState<string>('-1');
  const [onlyDrift, setOnlyDrift] = useState<boolean>(false);
  const [sortBy, setSortBy] = useState<'name' | 'apps'>('name');
  const [searchText, setSearchText] = useState<string>('');
  const [showCloudCols, setShowCloudCols] = useState<boolean>(false);
  const [showExtraInstalled, setShowExtraInstalled] = useState<boolean>(false);

  const [closedDesktop, setClosedDesktop] = useState<boolean>(false);
  const [mobileOpen, setMobileOpen] = useState<boolean>(false);
  const [selectedSkill, setSelectedSkill] = useState<string | null>(null);
  const [editingSkill, setEditingSkill] = useState<string | null>(null);
  const [externalPackage, setExternalPackage] = useState<{ seq: number; pkg: SkillPackage } | null>(null);

  const [favorites, setFavorites] = useState<Set<string>>(loadFavorites);
  const [aliases, setAliases] = useState<Record<string, string>>(loadAliases);
  const [pending, setPending] = useState<Record<string, boolean>>({});
  const [togglingKey, setTogglingKey] = useState<string | null>(null);

  const [modal, setModal] = useState<ModalState | null>(null);
  const [toast, setToast] = useState<ToastState | null>(null);

  const [plan, setPlan] = useState<PlanResponse | null>(null);
  const [planLoading, setPlanLoading] = useState(false);
  const [applyBusy, setApplyBusy] = useState(false);
  const [planNotice, setPlanNotice] = useState<string | null>(null);
  const lastPlanReq = useRef<Record<string, unknown> | null>(null);
  const editorRef = useRef<EditorHandle>(null);
  const listRef = useRef<HTMLElement | null>(null);
  const toastTimer = useRef<number | null>(null);

  const updatePrefs = useCallback((next: Partial<UiPrefs>) => {
    setPrefs((prev) => {
      const merged = { ...prev, ...next };
      savePrefs(merged);
      return merged;
    });
  }, []);

  const pushToast = useCallback((text: string, undo?: ToastUndo) => {
    if (toastTimer.current !== null) window.clearTimeout(toastTimer.current);
    setToast({ id: Date.now() + Math.random(), text, undo });
    toastTimer.current = window.setTimeout(() => setToast(null), undo ? 10000 : 6000);
  }, []);

  const refreshAll = useCallback(async () => {
    const [s, m] = await Promise.all([
      apiCall<StateResponse>('GET', '/api/state'),
      apiCall<MatrixResponse>('GET', '/api/matrix'),
    ]);
    setState(s);
    setMatrix(m);
    setLoadError(null);
  }, []);

  const refreshMatrix = useCallback(async () => {
    const m = await apiCall<MatrixResponse>('GET', '/api/matrix');
    setMatrix(m);
  }, []);

  useEffect(() => {
    refreshAll().catch((e) => setLoadError(errorMessage(e)));
  }, [refreshAll]);

  useEffect(() => {
    try {
      const mq = window.matchMedia('(prefers-color-scheme: dark)');
      const handler = (e: MediaQueryListEvent) => setSystemDark(e.matches);
      mq.addEventListener('change', handler);
      return () => mq.removeEventListener('change', handler);
    } catch {
      return undefined;
    }
  }, []);

  useEffect(() => {
    document.documentElement.classList.toggle('dark', dark);
  }, [dark]);

  useEffect(() => {
    document.body.classList.toggle('closed', closedDesktop);
    document.body.classList.toggle('mobile', mobileOpen);
  }, [closedDesktop, mobileOpen]);

  useEffect(() => {
    document.body.classList.toggle('detail-open', selectedSkill !== null && !editingSkill);
    return () => {
      document.body.classList.remove('detail-open');
    };
  }, [selectedSkill, editingSkill]);

  const requestNavigation = useCallback(
    (action: () => void) => {
      if (editingSkill && prefs.confirmUnsaved && editorRef.current?.isDirty()) {
        setModal({ type: 'unsaved', action });
      } else {
        action();
      }
    },
    [editingSkill, prefs.confirmUnsaved],
  );

  const closeDetail = useCallback((skillName?: string | null) => {
    const name = skillName ?? selectedSkill;
    setSelectedSkill(null);
    if (name) {
      window.requestAnimationFrame(() => {
        const btn = document.querySelector(`[data-skill="${CSS.escape(name)}"] .desc`) as HTMLElement | null;
        btn?.focus();
      });
    }
  }, [selectedSkill]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setMobileOpen(false);
        setModal({ type: 'search' });
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === ',') {
        e.preventDefault();
        setModal({ type: 'settings' });
        return;
      }
      if (e.key === 'Escape' && !modal) {
        if (mobileOpen) setMobileOpen(false);
        else if (selectedSkill && !editingSkill) closeDetail();
      }
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [modal, mobileOpen, selectedSkill, editingSkill, closeDetail]);

  const storageGroups = useMemo(() => buildStorageGroups(matrix), [matrix]);
  const rowByName = useMemo(() => {
    const m = new Map<string, MatrixResponse['matrix_rows'][number]>();
    if (matrix) for (const r of matrix.matrix_rows) m.set(r.name, r);
    return m;
  }, [matrix]);

  const baseOn = useCallback(
    (targetId: string, skillName: string): boolean => {
      if (!matrix) return false;
      const row = rowByName.get(skillName);
      return cellMounted(row?.per_target[targetId]);
    },
    [matrix, rowByName],
  );

  const isOn = useCallback(
    (targetId: string, skillName: string): boolean => {
      const k = `${targetId}::${skillName}`;
      return k in pending ? pending[k] : baseOn(targetId, skillName);
    },
    [pending, baseOn],
  );

  const isStaged = useCallback(
    (targetId: string, skillName: string): boolean => {
      const k = `${targetId}::${skillName}`;
      return k in pending && pending[k] !== baseOn(targetId, skillName);
    },
    [pending, baseOn],
  );

  const togglePending = useCallback(
    (targetId: string, skillName: string) => {
      const key = `${targetId}::${skillName}`;
      const cur = key in pending ? pending[key] : baseOn(targetId, skillName);
      const nextVal = !cur;
      setPending((prev) => {
        const next = { ...prev };
        if (nextVal === baseOn(targetId, skillName)) delete next[key];
        else next[key] = nextVal;
        return next;
      });
    },
    [pending, baseOn],
  );

  // Pure single-switch toggle: direct apply via /api/toggle with Undo toast (never touches unrelated skills).
  const handleSingleToggle = useCallback(
    async (targetId: string, skillName: string) => {
      const key = `${targetId}::${skillName}`;
      if (togglingKey) return;
      const currentlyOn = baseOn(targetId, skillName);
      const labelTarget =
        storageGroups.find((g) => g.repId === targetId)?.label ||
        matrix?.targets.find((t) => t.id === targetId)?.label ||
        targetId;
      const sharedSubs =
        storageGroups.find((g) => g.repId === targetId)?.subLabels ?? [];
      setTogglingKey(key);
      try {
        const res = await apiCall<ToggleResponse>('POST', '/api/toggle', {
          target_id: targetId,
          add_skills: currentlyOn ? [] : [skillName],
          remove_skills: currentlyOn ? [skillName] : [],
          link_mode: 'auto',
        });
        if (res.matrix) setMatrix(res.matrix);
        else await refreshMatrix();
        setPending((prev) => {
          const next = { ...prev };
          delete next[key];
          return next;
        });
        if (res.noop) {
          pushToast(`状态未改变（已是${currentlyOn ? '开启' : '关闭'}状态）`);
        } else {
          const extra = sharedSubs.length > 0 ? `（共享目录同时影响 ${sharedSubs.join('、')}）` : '';
          pushToast(
            `已在 ${labelTarget} ${currentlyOn ? '停用' : '启用'} ${aliases[skillName]?.trim() || skillName}${extra}`,
            res.txn_id ? { kind: 'switch', txnId: res.txn_id } : undefined,
          );
        }
      } catch (err) {
        pushToast(`操作未完成：${errorMessage(err)}`);
      } finally {
        setTogglingKey(null);
      }
    },
    [togglingKey, baseOn, storageGroups, matrix, aliases, pushToast, refreshMatrix],
  );

  const handleUndoSwitch = useCallback(
    async (txnId: string) => {
      try {
        const res = await apiCall<UndoResponse>('POST', '/api/undo', { txn_id: txnId });
        if (res.matrix) setMatrix(res.matrix);
        else await refreshMatrix();
        if (res.undone) pushToast('已撤销上一次更改');
        else pushToast(`部分恢复：${res.skipped_external_changes?.length ?? 0} 处外部修改已保留`);
      } catch (err) {
        pushToast(`撤销未完成：${errorMessage(err)}`);
      }
    },
    [pushToast, refreshMatrix],
  );

  const handleUndoSkillSave = useCallback(
    async (name: string, backupId: string) => {
      try {
        const res = await apiCall<{ restored: boolean; matrix: MatrixResponse; package: SkillPackage }>(
          'POST',
          '/api/skills/undo-save',
          { name, backup_id: backupId },
        );
        if (res.matrix) setMatrix(res.matrix);
        if (res.package) {
          setExternalPackage({ seq: Date.now() + Math.random(), pkg: res.package });
        }
        pushToast('已撤销上次保存，恢复到保存前版本');
      } catch (err) {
        pushToast(`撤销保存未完成（若之后又有修改会先保护新改动）：${errorMessage(err)}`);
      }
    },
    [pushToast],
  );

  const handleToastUndo = useCallback(
    (u: ToastUndo) => {
      setToast(null);
      if (u.kind === 'switch') void handleUndoSwitch(u.txnId);
      else void handleUndoSkillSave(u.name, u.backupId);
    },
    [handleUndoSwitch, handleUndoSkillSave],
  );

  const toggleFavorite = useCallback((name: string) => {
    setFavorites((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      saveFavorites(next);
      return next;
    });
  }, []);

  const handleAliasChange = useCallback((name: string, value: string) => {
    setAliases((prev) => {
      const next = { ...prev, [name]: value };
      saveAliases(next);
      return next;
    });
  }, []);

  const stagedKeys = useMemo(
    () =>
      Object.keys(pending).filter((k) => {
        const idx = k.indexOf('::');
        const tid = k.slice(0, idx);
        const name = k.slice(idx + 2);
        return pending[k] !== baseOn(tid, name);
      }),
    [pending, baseOn],
  );
  const stagedCount = stagedKeys.length;
  const stagedTargetCount = new Set(stagedKeys.map((k) => k.slice(0, k.indexOf('::')))).size;

  // Build PURE INCREMENTAL toggle plan (add_skills / remove_skills, never full `skills` set).
  const buildTogglePlanRequest = useCallback((): Record<string, unknown> => {
    const byTarget = new Map<string, Array<[string, boolean]>>();
    for (const k of stagedKeys) {
      const idx = k.indexOf('::');
      const tid = k.slice(0, idx);
      const name = k.slice(idx + 2);
      const arr = byTarget.get(tid) ?? [];
      arr.push([name, pending[k]]);
      byTarget.set(tid, arr);
    }
    const changes = Array.from(byTarget.entries()).map(([tid, items]) => ({
      target_id: tid,
      add_skills: items.filter(([, v]) => v).map(([n]) => n).sort(),
      remove_skills: items.filter(([, v]) => !v).map(([n]) => n).sort(),
      prune_managed: false,
      link_mode: 'auto',
    }));
    return { changes, link_mode: 'auto' };
  }, [stagedKeys, pending]);

  const fetchPlan = useCallback(async (reqPayload: Record<string, unknown>, preserveNotice?: string) => {
    lastPlanReq.current = reqPayload;
    setPlanLoading(true);
    setPlanNotice(preserveNotice ?? null);
    try {
      const p = await apiCall<PlanResponse>('POST', '/api/plan', reqPayload);
      setPlan(p);
    } catch (err) {
      setPlanNotice(`无法生成预览：${errorMessage(err)}`);
    } finally {
      setPlanLoading(false);
    }
  }, []);

  const openPreview = useCallback(() => {
    if (stagedCount === 0) return;
    const reqPayload = buildTogglePlanRequest();
    setModal({ type: 'preview' });
    setPlan(null);
    void fetchPlan(reqPayload);
  }, [stagedCount, buildTogglePlanRequest, fetchPlan]);

  const handleSyncOutdated = useCallback(
    (skillName: string) => {
      if (!matrix) return;
      const row = matrix.matrix_rows.find((r) => r.name === skillName);
      if (!row) return;
      const driftedIds = new Set(
        matrix.targets
          .filter((t) => !t.cloud && row.per_target[t.id]?.status === 'drifted')
          .map((t) => t.id),
      );
      const repIds = storageGroups
        .filter((g) => g.memberIds.some((id) => driftedIds.has(id)))
        .map((g) => g.repId);
      if (repIds.length === 0) {
        pushToast('所有已安装的应用副本都已是当前版本');
        return;
      }
      const reqPayload = {
        changes: repIds.map((tid) => ({
          target_id: tid,
          update_skills: [skillName],
          link_mode: 'auto',
          prune_managed: false,
        })),
        link_mode: 'auto',
      };
      setModal({ type: 'preview' });
      setPlan(null);
      void fetchPlan(reqPayload);
    },
    [matrix, storageGroups, fetchPlan, pushToast],
  );

  const applyPlan = useCallback(async () => {
    if (!plan || !lastPlanReq.current) return;
    setApplyBusy(true);
    setPlanNotice(null);
    try {
      const body: Record<string, unknown> = { expected_plan_id: plan.plan_id };
      if (plan.selection) body.selection = plan.selection;
      else body.selection = lastPlanReq.current;
      const res = await apiCall<ApplyResponse>('POST', '/api/apply', body);
      setPending({});
      setModal(null);
      if (res.matrix) setMatrix(res.matrix);
      else await refreshMatrix();
      pushToast('更改已应用', res.txn_id ? { kind: 'switch', txnId: res.txn_id } : undefined);
    } catch (err) {
      if (errorStatus(err) === 409 || errorCode(err) === 'stale_plan') {
        if (lastPlanReq.current) {
          await fetchPlan(lastPlanReq.current, '有应用在预览后发生了变化。已刷新最新预览，请确认后再应用。');
        }
      } else {
        setPlanNotice(`应用未完成：${errorMessage(err)}`);
        await refreshMatrix().catch(() => {});
      }
    } finally {
      setApplyBusy(false);
    }
  }, [plan, fetchPlan, pushToast, refreshMatrix]);

  const libraryNames = useMemo(() => (matrix ? matrix.library.map((s) => s.name) : []), [matrix]);
  const libMap = useMemo(() => {
    const m = new Map<string, MatrixResponse['library'][number]>();
    if (matrix) for (const s of matrix.library) m.set(s.name, s);
    return m;
  }, [matrix]);
  const driftedLibNames = useMemo(() => {
    if (!matrix) return [] as string[];
    const set = new Set<string>();
    for (const r of matrix.matrix_rows) {
      if (!r.in_library) continue;
      const hasDrift = storageGroups.some((g) => r.per_target[g.repId]?.status === 'drifted');
      if (hasDrift) set.add(r.name);
    }
    return Array.from(set);
  }, [matrix, storageGroups]);

  if (!matrix || !state) {
    return (
      <div className="center-state">
        <BrandMark />
        {loadError ? (
          <>
            <p>无法连接到本地核心：{loadError}</p>
            <button
              type="button"
              className="primary"
              onClick={() => {
                setLoadError(null);
                refreshAll().catch((e) => setLoadError(errorMessage(e)));
              }}
            >
              重试
            </button>
          </>
        ) : (
          <p>正在读取本地技能库…</p>
        )}
      </div>
    );
  }

  function jump(nextSection: string) {
    setSection(nextSection);
    setAppTab(0);
    setLibTab(0);
    setTargetFilter('-1');
    setOnlyDrift(false);
    setMobileOpen(false);
    setSelectedSkill(null);
  }

  const openEditor = (name: string) => {
    requestNavigation(() => {
      setSelectedSkill(null);
      setModal(null);
      setEditingSkill(name);
      setMobileOpen(false);
      window.scrollTo(0, 0);
    });
  };

  const activeCollection = section.startsWith('col:')
    ? state.collections.find((c) => `col:${c.name}` === section)
    : undefined;
  const isAppPage = section === 'apps';
  const appTargetId = section.startsWith('app:') ? section.slice(4) : null;

  // Shared row metadata
  const enabledGroupsFor = (name: string): StorageGroup[] =>
    storageGroups.filter((g) => baseEnabledInGroup(matrix, g, name));
  const rowDescription = (name: string): string =>
    libMap.get(name)?.description || '这个技能尚未添加说明。';
  const displayNameOf = (name: string): string => aliases[name]?.trim() || name;

  // Library view names & filters (no misleading global 启用/未启用 tabs when 全部应用).

  let sectionNames: string[] = libraryNames;
  if (section === 'favorites') sectionNames = libraryNames.filter((n) => favorites.has(n));
  else if (activeCollection) sectionNames = activeCollection.skills.filter((n) => libMap.has(n));

  const filterGroup = targetFilter !== '-1' ? storageGroups.find((g) => g.repId === targetFilter) : undefined;
  const filterCloudTarget =
    targetFilter !== '-1' && !filterGroup ? matrix.targets.find((t) => t.id === targetFilter) : undefined;

  let libFiltered = sectionNames.filter((n) => {
    if (searchText.trim() && !`${n} ${aliases[n] ?? ''} ${rowDescription(n)}`.toLowerCase().includes(searchText.trim().toLowerCase())) {
      return false;
    }
    if (onlyDrift && !driftedLibNames.includes(n)) return false;
    if (filterGroup) {
      const on = isOn(filterGroup.repId, n);
      if (libTab === 1) return on;
      if (libTab === 2) return !on;
    } else if (filterCloudTarget) {
      const on = isOn(filterCloudTarget.id, n);
      if (libTab === 1) return on;
      if (libTab === 2) return !on;
    }
    return true;
  });

  libFiltered = [...libFiltered].sort((a, b) => {
    if (sortBy === 'apps') {
      const d = enabledGroupsFor(b).length - enabledGroupsFor(a).length;
      if (d !== 0) return d;
    }
    return displayNameOf(a).localeCompare(displayNameOf(b), 'zh-Hans-CN');
  });

  const filterTargetLabel = filterGroup?.label || filterCloudTarget?.label || '';

  // Apps page data
  const groupForAppId = appTargetId ? storageGroups.find((g) => g.repId === appTargetId) : undefined;
  const cloudTargetForAppId =
    appTargetId && !groupForAppId ? matrix.targets.find((t) => t.id === appTargetId) : undefined;
  const activeAppLabel = groupForAppId?.label || cloudTargetForAppId?.label || '';
  const activeAppTargetId = groupForAppId?.repId || cloudTargetForAppId?.id || '';

  const appSkillNames = libraryNames.filter((n) => {
    const on = activeAppTargetId ? baseOn(activeAppTargetId, n) : false;
    if (appTab === 1 && !on) return false;
    if (appTab === 2 && on) return false;
    if (searchText.trim() && !`${n} ${aliases[n] ?? ''} ${rowDescription(n)}`.toLowerCase().includes(searchText.trim().toLowerCase())) {
      return false;
    }
    return true;
  });

  const nonLibraryOnApp = appTargetId
    ? matrix.matrix_rows
        .filter((r) => !r.in_library && cellMounted(r.per_target[appTargetId]))
        .map((r) => r.name)
    : [];

  const matrixCols = (() => {
    const groups = filterGroup
      ? storageGroups.filter((g) => g.repId === filterGroup.repId)
      : targetFilter !== '-1' && filterCloudTarget
        ? []
        : storageGroups;
    const cloudExtras =
      filterCloudTarget ? [filterCloudTarget] : showCloudCols ? matrix.targets.filter((t) => t.cloud) : [];
    return [
      ...groups.map((g) => ({ key: g.repId, label: g.label, sub: g.subLabels.length > 0 ? '共享目录' : '', cloud: false })),
      ...cloudExtras.map((t) => ({ key: t.id, label: t.label, sub: '导出暂存', cloud: true })),
    ];
  })();

  const matrixRows = libFiltered
    .map((n) => ({ name: n, inLibrary: libMap.has(n) }))
    .concat(
      view === 'matrix' && showExtraInstalled
        ? matrix.matrix_rows.filter((r) => !r.in_library).map((r) => ({ name: r.name, inLibrary: false }))
        : [],
    );

  const gridCols = `minmax(190px, 1fr) repeat(${Math.max(1, matrixCols.length)}, 112px)`;
  const gridMinWidth = `${210 + Math.max(1, matrixCols.length) * 112}px`;

  const pageTitle = editingSkill
    ? `编辑 · ${displayNameOf(editingSkill)}`
    : isAppPage
      ? '应用'
      : appTargetId
        ? activeAppLabel
        : section === 'favorites'
          ? '我的收藏'
          : activeCollection
            ? activeCollection.name
            : '技能库';

  const toggleSidebar = () => {
    if (window.matchMedia('(max-width: 760px)').matches) setMobileOpen((o) => !o);
    else setClosedDesktop((c) => !c);
  };

  const onEditorKeyDownList = (e: React.KeyboardEvent<HTMLElement>) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const container = listRef.current;
    if (!container) return;
    const items = Array.from(container.querySelectorAll<HTMLElement>('.row .desc'));
    const idx = items.indexOf(document.activeElement as HTMLElement);
    if (idx < 0) return;
    e.preventDefault();
    const nextIdx = e.key === 'ArrowDown' ? Math.min(items.length - 1, idx + 1) : Math.max(0, idx - 1);
    items[nextIdx]?.focus();
  };

  return (
    <>
      <div className="mobile-shade" onClick={() => setMobileOpen(false)} />
      <aside className="sidebar">
        <div className="between">
          <div className="brand">
            <BrandMark />
            Organon
          </div>
          <button
            type="button"
            className="icon"
            aria-label="搜索"
            title="搜索技能 (Ctrl K)"
            onClick={() => {
              setMobileOpen(false);
              setModal({ type: 'search' });
            }}
          >
            <Icon name="search" />
          </button>
        </div>
        <nav aria-label="主导航">
          <button type="button" onClick={() => setModal({ type: 'new-skill' })}>
            <Icon name="plus" />
            <span className="nav-label">添加技能</span>
          </button>
          <button
            type="button"
            className={section === 'library' ? 'sel' : ''}
            onClick={() => requestNavigation(() => jump('library'))}
          >
            <Icon name="lib" />
            <span className="nav-label">技能库</span>
          </button>
          <button
            type="button"
            className={section === 'apps' || section.startsWith('app:') ? 'sel' : ''}
            onClick={() => requestNavigation(() => jump('apps'))}
          >
            <Icon name="box" />
            <span className="nav-label">应用</span>
          </button>
          <button
            type="button"
            className={section === 'favorites' ? 'sel' : ''}
            onClick={() => requestNavigation(() => jump('favorites'))}
          >
            <Icon name="star" />
            <span className="nav-label">我的收藏</span>
          </button>
          <h3>
            <span>分组</span>
            <button
              type="button"
              className="icon"
              aria-label="新建分组"
              title="新建分组（用于给技能归类）"
              onClick={() => setModal({ type: 'collection' })}
            >
              <Icon name="plus" />
            </button>
          </h3>
          {state.collections.map((c) => {
            const key = `col:${c.name}`;
            return (
              <button
                type="button"
                key={c.name}
                className={section === key ? 'sel' : ''}
                onClick={() => requestNavigation(() => jump(key))}
                title={c.description || c.name}
              >
                <Icon name="folder" />
                <span className="nav-label">{c.name}</span>
              </button>
            );
          })}
        </nav>
        <footer>
          <button type="button" className="nav-row sidebar-foot-btn" onClick={() => setModal({ type: 'history' })}>
            <Icon name="undo" />
            <span>最近变更</span>
          </button>
          <button type="button" className="nav-row sidebar-foot-btn" onClick={() => setModal({ type: 'settings' })}>
            <Icon name="gear" />
            <span>设置</span>
            <small className="foot-kbd">Ctrl ,</small>
          </button>
          <div className="line account">
            <span className="avatar">O</span>
            <div>
              <b>{state.library_label}</b>
              <small>本地技能库 · 离线核心</small>
            </div>
          </div>
        </footer>
      </aside>

      <main>
        <div className={`wrap${editingSkill ? ' editor-wrap' : ''}`}>
          <div className="topbar-strip">
            <div className="topbar-left">
              <button
                type="button"
                className="icon"
                aria-label="切换侧栏"
                title={closedDesktop ? '展开侧栏' : '收起侧栏'}
                onClick={toggleSidebar}
              >
                <Icon name="side" />
              </button>
              <span className="crumb">{pageTitle}</span>
            </div>
            <div className="topbar-right">
              <button
                type="button"
                className="icon"
                aria-label="导出"
                title="导出技能"
                onClick={() => setModal({ type: 'export' })}
              >
                <Icon name="export" />
              </button>
              <button
                type="button"
                className="icon"
                aria-label="切换深浅色"
                title={dark ? '切换为浅色模式' : '切换为深色模式'}
                onClick={() => updatePrefs({ themeMode: dark ? 'light' : 'dark' })}
              >
                <Icon name={dark ? 'sun' : 'moon'} />
              </button>
              <button
                type="button"
                className="icon mobile-only-btn"
                aria-label="移动端添加技能"
                title="添加技能"
                onClick={() => setModal({ type: 'new-skill' })}
              >
                <Icon name="plus" />
              </button>
            </div>
          </div>

          {editingSkill ? (
            <EditorPage
              ref={editorRef}
              skillName={editingSkill}
              matrix={matrix}
              defaultSplit={prefs.editorSplit}
              onBack={() => requestNavigation(() => setEditingSkill(null))}
              onMatrixChange={setMatrix}
              onOpenVersions={(name) => setModal({ type: 'versions', name })}
              onSyncOutdated={handleSyncOutdated}
              onNotify={(msg, undo) =>
                pushToast(
                  msg,
                  undo ? { kind: 'skill', backupId: undo.backupId, name: undo.name } : undefined,
                )
              }
              externalPackage={externalPackage}
              alias={aliases[editingSkill] ?? ''}
              onAliasChange={(v) => handleAliasChange(editingSkill, v)}
            />
          ) : isAppPage ? (
            <>
              <header className="topbar">
                <h1>
                  应用<small>{storageGroups.length}</small>
                </h1>
                <button type="button" className="primary" onClick={() => setModal({ type: 'targets' })}>
                  <Icon name="plus" />
                  添加应用
                </button>
              </header>
              <section aria-label="本机应用列表" style={{ marginTop: 14 }}>
                {storageGroups.map((g) => {
                  const enabledN = libraryNames.filter((n) => baseEnabledInGroup(matrix, g, n)).length;
                  const driftN = libraryNames.filter(
                    (n) => rowByName.get(n)?.per_target[g.repId]?.status === 'drifted',
                  ).length;
                  return (
                    <div
                      className="row app-overview-row"
                      key={g.key}
                      data-app={g.repId}
                      onClick={() => jump(`app:${g.repId}`)}
                    >
                      <Icon name="box" className="sk" />
                      <button
                        type="button"
                        className="desc"
                        onClick={(e) => {
                          e.stopPropagation();
                          jump(`app:${g.repId}`);
                        }}
                      >
                        <b>
                          {g.label}
                          {g.subLabels.length > 0 ? (
                            <span
                              className="share-tag"
                              title={`与 ${g.subLabels.join('、')} 共用同一技能目录，开关只写一次`}
                            >
                              <Icon name="link" />
                              共用 {g.subLabels.join('、')}
                            </span>
                          ) : null}
                        </b>
                      </button>
                      <span className="app-cov-block">
                        <CoverageBar total={libraryNames.length} on={enabledN} drift={driftN} />
                        {driftN > 0 ? (
                          <span className="app-status-line warn">{driftN} 个版本不同</span>
                        ) : (
                          <span className="app-status-line">与库一致</span>
                        )}
                      </span>
                      <span className="count" title={`管理 ${g.label}`} aria-label={`管理 ${g.label}`}>
                        <Icon name="next" />
                      </span>
                    </div>
                  );
                })}
              </section>

              {matrix.targets.some((t) => t.cloud) ? (
                <>
                  <h3 className="apps-subhead">
                    云端上传包
                    <HelpDot text="只写入本地暂存目录，需手动上传到 Claude.ai 或 ChatGPT 后才生效；不计入本机已启用数。" />
                  </h3>
                  {matrix.targets
                    .filter((t) => t.cloud)
                    .map((t) => (
                      <div
                        className="row app-overview-row"
                        key={t.id}
                        data-app={t.id}
                        onClick={() => jump(`app:${t.id}`)}
                      >
                        <Icon name="export" className="sk" />
                        <button
                          type="button"
                          className="desc"
                          onClick={(e) => {
                            e.stopPropagation();
                            jump(`app:${t.id}`);
                          }}
                        >
                          <b>{t.label}</b>
                        </button>
                        <span className="app-cov-block">
                          <span className="app-status-line">已暂存 {t.mounted_count}</span>
                        </span>
                        <span className="count" title={`查看 ${t.label}`}>
                          <Icon name="next" />
                        </span>
                      </div>
                    ))}
                </>
              ) : null}
            </>
          ) : appTargetId ? (
            <>
              <div className="group" style={{ marginBottom: 10 }}>
                <button type="button" className="link-btn" onClick={() => jump('apps')}>
                  ← 返回应用
                </button>
              </div>
              {(() => {
                const appOnCount = activeAppTargetId
                  ? libraryNames.filter((n) => baseOn(activeAppTargetId, n)).length
                  : 0;
                const appDriftN = activeAppTargetId
                  ? libraryNames.filter(
                      (n) => rowByName.get(n)?.per_target[activeAppTargetId]?.status === 'drifted',
                    ).length
                  : 0;
                const tabCounts = [
                  libraryNames.length,
                  appOnCount,
                  Math.max(0, libraryNames.length - appOnCount),
                ];
                return (
                  <>
                    <header className="topbar">
                      <h1>
                        {activeAppLabel}
                        <small>
                          {appOnCount} / {libraryNames.length}
                        </small>
                      </h1>
                    </header>
                    <div className="app-meta-strip">
                      <CoverageBar total={libraryNames.length} on={appOnCount} drift={appDriftN} />
                      {groupForAppId && groupForAppId.subLabels.length > 0 ? (
                        <span
                          className="share-tag"
                          style={{ marginLeft: 0 }}
                          title={`与 ${groupForAppId.subLabels.join('、')} 指向同一物理目录，这里的开关同时影响它们`}
                        >
                          <Icon name="link" />
                          共用 {groupForAppId.subLabels.join('、')}
                        </span>
                      ) : null}
                      <span className="app-status-line">
                        {cloudTargetForAppId ? '本地暂存目录' : '自动备份 · 可撤销'}
                      </span>
                      <HelpDot
                        text={
                          cloudTargetForAppId
                            ? '开关只写入本地暂存副本（自动备份可撤销），需手动上传到网页应用后才会生效。'
                            : '开关直接生效并自动备份，可在弹出提示里一键「撤销」。停用只解除这里的挂载或移入本地备份，不删除链接源文件。'
                        }
                      />
                    </div>
                    <div className="tools">
                      <div className="group">
                        {['全部', '已启用', '未启用'].map((label, i) => (
                          <button
                            type="button"
                            key={label}
                            aria-label={label}
                            className={`tab${appTab === i ? ' sel' : ''}`}
                            onClick={() => setAppTab(i)}
                          >
                            {label}
                            <small className="tab-n">{tabCounts[i]}</small>
                          </button>
                        ))}
                      </div>
                        <input
                          className="inline-search"
                          value={searchText}
                          onChange={(e) => setSearchText(e.target.value)}
                          placeholder="搜索"
                          aria-label="应用内搜索技能"
                        />
                      </div>
                    <section aria-label={`${activeAppLabel} 技能开关`} style={{ marginTop: 4 }}>
                      {appSkillNames.map((name) => {
                        const on = isOn(activeAppTargetId, name);
                        const cell = rowByName.get(name)?.per_target[activeAppTargetId];
                        return (
                          <div className="row app-switch-row" key={name} data-skill={name}>
                            <Icon name={skillIcon(name)} className="sk" />
                            <button type="button" className="desc" onClick={() => setSelectedSkill(name)}>
                              <b title={name}>{displayNameOf(name)}</b>
                              <small>{rowDescription(name)}</small>
                            </button>
                            {cell?.status === 'drifted' && on ? (
                              <span className="row-note drift-warn">版本不同</span>
                            ) : null}
                            <Switch checked={on} label={displayNameOf(name)} onChange={() => void handleSingleToggle(activeAppTargetId, name)} />
                            <button
                              type="button"
                              className="icon row-edit-btn always-visible"
                              aria-label={`编辑 ${name}`}
                              title="编辑技能内容"
                              onClick={() => openEditor(name)}
                            >
                              <Icon name="pen" />
                            </button>
                          </div>
                        );
                      })}
                    </section>
                    {nonLibraryOnApp.length > 0 ? (
                      <details style={{ marginTop: 20 }}>
                        <summary>仅此应用独有（未入库） · {nonLibraryOnApp.length} 项</summary>
                        <p className="muted detail-small-note">关闭只移入本地备份，不影响其他目录。</p>
                        {nonLibraryOnApp.map((name) => (
                          <div className="entry" key={name}>
                            <span>{name}</span>
                            <Switch
                              checked={true}
                              label={`停用 ${name}`}
                              onChange={() => void handleSingleToggle(activeAppTargetId, name)}
                            />
                          </div>
                        ))}
                      </details>
                    ) : null}
                  </>
                );
              })()}
            </>
          ) : (
            <>
              <header className="topbar">
                <h1>
                  {pageTitle}
                  <small>{view === 'matrix' ? matrixRows.length : libFiltered.length}</small>
                </h1>
                <div className="group" style={{ gap: 3 }}>
                  <button
                    type="button"
                    className={`icon${view === 'list' ? ' sel' : ''}`}
                    title="列表视图"
                    aria-label="列表视图"
                    onClick={() => updatePrefs({ defaultView: 'list' })}
                  >
                    <Icon name="list" />
                  </button>
                  <button
                    type="button"
                    className={`icon${view === 'matrix' ? ' sel' : ''}`}
                    title="矩阵视图"
                    aria-label="矩阵视图"
                    onClick={() => updatePrefs({ defaultView: 'matrix' })}
                  >
                    <Icon name="grid" />
                  </button>
                </div>
              </header>

              <div className="tools">
                {targetFilter !== '-1' ? (
                  (() => {
                    const scopeId = filterGroup?.repId || filterCloudTarget?.id || targetFilter;
                    const scopedOn = sectionNames.filter((n) => isOn(scopeId, n)).length;
                    const counts = [sectionNames.length, scopedOn, Math.max(0, sectionNames.length - scopedOn)];
                    return (
                      <div className="group">
                        <span className="muted scoped-label">在 {filterTargetLabel} 中：</span>
                        {['全部', '已启用', '未启用'].map((label, i) => (
                          <button
                            type="button"
                            key={label}
                            aria-label={label}
                            className={`tab${libTab === i ? ' sel' : ''}`}
                            onClick={() => setLibTab(i)}
                          >
                            {label}
                            <small className="tab-n">{counts[i]}</small>
                          </button>
                        ))}
                      </div>
                    );
                  })()
                ) : (
                  <div className="group">
                    <input
                      className="inline-search"
                      value={searchText}
                      onChange={(e) => setSearchText(e.target.value)}
                      placeholder="搜索技能"
                      aria-label="筛选技能列表"
                    />
                    <select
                      className="sort-select"
                      aria-label="排序方式"
                      value={sortBy}
                      onChange={(e) => setSortBy(e.target.value as 'name' | 'apps')}
                    >
                      <option value="name">按名称</option>
                      <option value="apps">按应用数</option>
                    </select>
                  </div>
                )}
                <div className="group">
                  <label className="filter">
                    <select
                      aria-label="筛选应用"
                      value={targetFilter}
                      onChange={(e) => {
                        setTargetFilter(e.target.value);
                        setLibTab(0);
                      }}
                    >
                      <option value="-1">全部应用</option>
                      {storageGroups.map((g) => (
                        <option key={g.key} value={g.repId}>
                          {g.label}
                        </option>
                      ))}
                      {matrix.targets
                        .filter((t) => t.cloud)
                        .map((t) => (
                          <option key={t.id} value={t.id}>
                            {t.label}（云端导出）
                          </option>
                        ))}
                    </select>
                    <Icon name="down" />
                  </label>
                </div>
              </div>

              {view === 'list' && (driftedLibNames.length > 0 || onlyDrift) ? (
                <div className="anomaly-bar">
                  <span>
                    {driftedLibNames.length > 0
                      ? `${driftedLibNames.length} 个技能与应用版本不同`
                      : '已筛选版本不同的技能'}
                  </span>
                  <button type="button" className="link-btn" onClick={() => setOnlyDrift((d) => !d)}>
                    {onlyDrift ? '显示全部' : '只看这些'}
                  </button>
                </div>
              ) : null}

              {view === 'list' ? (
                <section aria-label="技能列表" ref={listRef} onKeyDown={onEditorKeyDownList}>
                  {libFiltered.length > 0 ? (
                    libFiltered.map((name) => {
                      const fav = favorites.has(name);
                      const enabledGroups = enabledGroupsFor(name);
                      const countLabel =
                        targetFilter !== '-1'
                          ? filterGroup
                            ? isOn(filterGroup.repId, name)
                              ? '已启用'
                              : '未启用'
                            : isOn(targetFilter, name)
                              ? '已暂存'
                              : '未暂存'
                          : enabledGroups.length
                            ? `${enabledGroups.length} 个应用`
                            : '未安装';
                      const infoTargets =
                        targetFilter !== '-1'
                          ? `当前筛选：${filterTargetLabel}`
                          : enabledGroups.length > 0
                            ? `已安装在：${enabledGroups.map((g) => g.label).join('、')}`
                            : '尚未安装到本地应用';
                      return (
                        <div
                          className={`row${selectedSkill === name ? ' is-selected' : ''}`}
                          key={name}
                          data-skill={name}
                          onClick={() => setSelectedSkill(name)}
                        >
                          <Icon name={skillIcon(name)} className="sk" />
                          <button
                            type="button"
                            className="desc"
                            onClick={(e) => {
                              e.stopPropagation();
                              setSelectedSkill(name);
                            }}
                          >
                            <b title={name}>{displayNameOf(name)}</b>
                            <small>{rowDescription(name)}</small>
                          </button>
                          {prefs.developerDetails ? (
                            <span className="muted dev-tok-hint mono">
                              ~{libMap.get(name)?.est_desc_tokens ?? 0} tok
                            </span>
                          ) : null}
                          <button
                            type="button"
                            className="icon row-edit-btn"
                            aria-label={`编辑 ${name}`}
                            title="编辑技能内容"
                            onClick={(e) => {
                              e.stopPropagation();
                              openEditor(name);
                            }}
                          >
                            <Icon name="pen" />
                          </button>
                          <button
                            type="button"
                            aria-label={`收藏 ${name}`}
                            aria-pressed={fav}
                            className={`icon fav${fav ? ' on' : ''}`}
                            onClick={(e) => {
                              e.stopPropagation();
                              toggleFavorite(name);
                            }}
                          >
                            <Icon name="star" />
                          </button>
                          <span className="count" title={infoTargets}>
                            {countLabel}
                            <Icon name="next" />
                          </span>
                        </div>
                      );
                    })
                  ) : (
                    <div className="empty">
                      {section === 'favorites'
                        ? '还没有收藏技能。把鼠标移到技能行上点击星标即可收藏。'
                        : '没有符合条件的技能。'}
                    </div>
                  )}
                </section>
              ) : (
                <>
                  <MatrixLegend />
                  <section className="grid" aria-label="技能矩阵">
                    <div className="matrix-head" style={{ gridTemplateColumns: gridCols, minWidth: gridMinWidth }}>
                      <span>技能</span>
                      {matrixCols.map((c) => (
                        <span key={c.key}>
                          {c.label}
                          {c.sub ? <small className="matrix-col-sub">{c.sub}</small> : null}
                        </span>
                      ))}
                    </div>
                    {matrixRows.length > 0 ? (
                      matrixRows.map(({ name, inLibrary }) => {
                        const lib = libMap.get(name);
                        return (
                          <div
                            className="matrix-row"
                            data-skill={name}
                            key={name}
                            style={{ gridTemplateColumns: gridCols, minWidth: gridMinWidth }}
                          >
                            <button
                              type="button"
                              className="matrix-skill"
                              onClick={() => setSelectedSkill(name)}
                              title={lib?.description || name}
                            >
                              <b style={{ fontWeight: 600 }}>{displayNameOf(name)}</b>
                              {!inLibrary ? <small>仅本机安装，未加入技能库</small> : null}
                            </button>
                            {matrixCols.map((c) => {
                              const on = isOn(c.key, name);
                              const staged = isStaged(c.key, name);
                              const status = rowByName.get(name)?.per_target[c.key]?.status;
                              return (
                                <button
                                  type="button"
                                  key={c.key}
                                  className={`cell${on ? ' active' : ''}${staged ? ' staged' : ''}`}
                                  aria-label={`${name} 在 ${c.label}`}
                                  aria-pressed={on}
                                  title={cellTooltipText({
                                    name,
                                    targetLabel: c.label,
                                    on,
                                    status,
                                    staged,
                                    isCloud: c.cloud,
                                  })}
                                  onClick={() => togglePending(c.key, name)}
                                >
                                  <CellContent on={on} status={status} staged={staged} isCloud={c.cloud} />
                                </button>
                              );
                            })}
                          </div>
                        );
                      })
                    ) : (
                      <div className="empty">这里暂时没有符合条件的技能</div>
                    )}
                  </section>
                  <div className="group" style={{ marginTop: 12, gap: 18, flexWrap: 'wrap' }}>
                    <button type="button" className="link-btn" onClick={() => setShowCloudCols((s) => !s)}>
                      {showCloudCols ? '隐藏云端导出列' : '显示云端导出列'}
                    </button>
                    {matrix.matrix_rows.some((r) => !r.in_library) ? (
                      <button type="button" className="link-btn" onClick={() => setShowExtraInstalled((s) => !s)}>
                        {showExtraInstalled ? '隐藏未加入技能库的本机项' : '查看未加入技能库的本机项'}
                      </button>
                    ) : null}
                  </div>
                </>
              )}

              {activeCollection ? (
                <div className="group" style={{ marginTop: 20, justifyContent: 'space-between', display: 'flex' }}>
                  <span className="hint" style={{ marginTop: 0 }}>
                    {activeCollection.description || '分组用于给技能归类，不会改变它们在各应用中的启用状态。'}
                  </span>
                  <button
                    type="button"
                    className="link-btn"
                    onClick={async () => {
                      try {
                        await apiCall('POST', '/api/collections/delete', { name: activeCollection.name });
                        requestNavigation(() => jump('library'));
                        await refreshAll();
                        pushToast('已删除分组（技能文件未改动）');
                      } catch (err) {
                        pushToast(`删除分组失败：${errorMessage(err)}`);
                      }
                    }}
                  >
                    删除分组
                  </button>
                </div>
              ) : null}
            </>
          )}
        </div>
      </main>

      {selectedSkill && !editingSkill ? (
        <DetailDrawer
          name={selectedSkill}
          matrix={matrix}
          isOn={isOn}
          onToggleSwitch={(targetId, skillName) => void handleSingleToggle(targetId, skillName)}
          togglingKey={togglingKey}
          isFavorite={favorites.has(selectedSkill)}
          onToggleFavorite={() => toggleFavorite(selectedSkill)}
          onEdit={openEditor}
          onExport={(skillName) => setModal({ type: 'export', initialSkill: skillName })}
          onOpenVersions={(skillName) => setModal({ type: 'versions', name: skillName })}
          alias={aliases[selectedSkill] ?? ''}
          onAliasChange={(v) => handleAliasChange(selectedSkill, v)}
          developerDetails={prefs.developerDetails}
          onClose={() => closeDetail()}
        />
      ) : null}

      {stagedCount > 0 ? (
        <div className="stage-dock" role="region" aria-label="待应用的更改">
          <span className="dock-count">{stagedCount} 项待变更</span>
          <span className="dock-sub">涉及 {stagedTargetCount} 个存储目录</span>
          <div className="group" style={{ gap: 6 }}>
            <button type="button" className="secondary-btn" onClick={() => setPending({})}>
              放弃
            </button>
            <button type="button" className="primary" onClick={openPreview}>
              预览变更
            </button>
          </div>
        </div>
      ) : null}

      {modal?.type === 'unsaved' ? (
        <Modal title="有未保存的修改" onClose={() => setModal(null)}>
          <p className="dialog-desc">当前编辑器里还有未保存的更改。直接离开会丢失这些草稿。</p>
          <div className="confirm" style={{ justifyContent: 'space-between' }}>
            <button type="button" className="secondary-btn" onClick={() => setModal(null)}>
              继续编辑
            </button>
            <div className="group">
              <button
                type="button"
                className="secondary-btn"
                onClick={() => {
                  editorRef.current?.discard();
                  const action = modal.action;
                  setModal(null);
                  action();
                }}
              >
                放弃修改
              </button>
              <button
                type="button"
                className="primary"
                onClick={async () => {
                  const ok = await editorRef.current?.save();
                  if (ok) {
                    const action = modal.action;
                    setModal(null);
                    action();
                  }
                }}
              >
                保存并离开
              </button>
            </div>
          </div>
        </Modal>
      ) : null}

      {modal?.type === 'preview' ? (
        <PreviewDialog
          plan={plan}
          loading={planLoading}
          busy={applyBusy}
          notice={planNotice}
          matrix={matrix}
          onClose={() => setModal(null)}
          onApply={applyPlan}
        />
      ) : null}

      {modal?.type === 'new-skill' ? (
        <NewSkillDialog
          onClose={() => setModal(null)}
          onCreated={async (created, existingMatrix) => {
            setModal(null);
            setSection('library');
            setSelectedSkill(null);
            if (existingMatrix) {
              setMatrix(existingMatrix);
              await refreshAll();
            } else {
              await refreshAll();
            }
            openEditor(created);
            pushToast(existingMatrix ? `已导入技能 ${created}` : `已创建技能 ${created}，开始编写吧`);
          }}
        />
      ) : null}

      {modal?.type === 'collection' ? (
        <NewCollectionDialog
          defaultSkills={libFiltered.length > 0 ? libFiltered.filter((n) => libMap.has(n)) : libraryNames}
          onClose={() => setModal(null)}
          onSaved={async (name) => {
            setModal(null);
            await refreshAll();
            setSection(`col:${name}`);
            pushToast('已保存分组');
          }}
        />
      ) : null}

      {modal?.type === 'export' ? (
        <ExportDialog matrix={matrix} initialSkill={modal.initialSkill} onClose={() => setModal(null)} />
      ) : null}

      {modal?.type === 'targets' ? (
        <TargetsDialog
          matrix={matrix}
          state={state}
          onClose={() => setModal(null)}
          onChanged={refreshAll}
        />
      ) : null}

      {modal?.type === 'settings' ? (
        <SettingsDialog
          prefs={prefs}
          onChangePrefs={updatePrefs}
          matrix={matrix}
          onClose={() => setModal(null)}
          onOpenTargets={() => setModal({ type: 'targets' })}
          onDiscoverTargets={async () => {
            await apiCall('POST', '/api/targets/discover', {});
            await refreshAll();
            pushToast('已完成本机应用目录检查');
          }}
          onNotify={(msg) => pushToast(msg)}
        />
      ) : null}

      {modal?.type === 'history' ? (
        <HistoryDialog
          matrix={matrix}
          onMatrixChange={setMatrix}
          onNotify={(msg) => pushToast(msg)}
          onClose={() => setModal(null)}
        />
      ) : null}

      {modal?.type === 'versions' ? (
        <VersionsDialog
          name={modal.name}
          onClose={() => setModal(null)}
          onRestored={(res: RestorePackageResponse, skillName: string) => {
            setModal(null);
            if (res.matrix) setMatrix(res.matrix);
            if (res.package) setExternalPackage({ seq: Date.now() + Math.random(), pkg: res.package });
            pushToast(
              `已恢复所选版本`,
              res.pre_restore_backup_id
                ? { kind: 'skill', backupId: res.pre_restore_backup_id, name: skillName }
                : undefined,
            );
          }}
        />
      ) : null}

      {modal?.type === 'search' ? (
        <SearchDialog
          matrix={matrix}
          dark={dark}
          view={view}
          onOpenSkill={(name) => {
            requestNavigation(() => {
              setModal(null);
              setEditingSkill(null);
              setSelectedSkill(name);
            });
          }}
          onAction={(action) => {
            if (action === 'toggle-view') {
              updatePrefs({ defaultView: view === 'matrix' ? 'list' : 'matrix' });
              setModal(null);
            } else if (action === 'toggle-dark') {
              updatePrefs({ themeMode: dark ? 'light' : 'dark' });
              setModal(null);
            } else if (action === 'new-skill') {
              setModal({ type: 'new-skill' });
            } else if (action === 'export') {
              setModal({ type: 'export' });
            } else if (action === 'open-settings') {
              setModal({ type: 'settings' });
            } else if (action === 'open-history') {
              setModal({ type: 'history' });
            } else {
              setModal({ type: 'targets' });
            }
          }}
          onClose={() => setModal(null)}
        />
      ) : null}

      {toast ? (
        <div className="toast-wrap" role="status" aria-live="polite">
          <div className="toast" key={toast.id}>
            <span>{toast.text}</span>
            {toast.undo ? (
              <button type="button" onClick={() => handleToastUndo(toast.undo!)}>
                撤销
              </button>
            ) : null}
          </div>
        </div>
      ) : null}
    </>
  );
}

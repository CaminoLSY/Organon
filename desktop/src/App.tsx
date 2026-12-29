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
import { PreviewDialog } from './PreviewDialog';
import { BrandMark, Icon, skillIcon } from './icons';
import type {
  ApplyResponse,
  MatrixResponse,
  PlanResponse,
  StateResponse,
  UndoResponse,
} from './types';

type ModalState =
  | { type: 'preview' }
  | { type: 'new-skill' }
  | { type: 'collection' }
  | { type: 'export'; initialSkill?: string }
  | { type: 'targets' }
  | { type: 'search' };

interface ToastState {
  id: number;
  text: string;
  txnId?: string;
}

const FAV_KEY = 'organon_favorites_v1';
const THEME_KEY = 'organon_theme_v1';
const VIEW_KEY = 'organon_view_v1';

function cellMounted(cellStatus?: string): boolean {
  return Boolean(cellStatus && cellStatus !== 'missing' && cellStatus !== 'broken_link');
}

export default function App() {
  const [state, setState] = useState<StateResponse | null>(null);
  const [matrix, setMatrix] = useState<MatrixResponse | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [dark, setDark] = useState<boolean>(() => {
    try {
      return localStorage.getItem(THEME_KEY) === 'dark';
    } catch {
      return false;
    }
  });
  const [view, setView] = useState<'list' | 'matrix'>(() => {
    try {
      return localStorage.getItem(VIEW_KEY) === 'matrix' ? 'matrix' : 'list';
    } catch {
      return 'list';
    }
  });
  const [section, setSection] = useState<string>('library');
  const [tab, setTab] = useState<number>(0);
  const [targetFilter, setTargetFilter] = useState<string>('-1');
  const [showCloudCols, setShowCloudCols] = useState<boolean>(false);
  const [showExtraInstalled, setShowExtraInstalled] = useState<boolean>(false);
  const [closedDesktop, setClosedDesktop] = useState<boolean>(false);
  const [mobileOpen, setMobileOpen] = useState<boolean>(false);
  const [selectedSkill, setSelectedSkill] = useState<string | null>(null);
  const [favorites, setFavorites] = useState<Set<string>>(() => {
    try {
      const raw = localStorage.getItem(FAV_KEY);
      return raw ? new Set(JSON.parse(raw) as string[]) : new Set();
    } catch {
      return new Set();
    }
  });
  const [pending, setPending] = useState<Record<string, boolean>>({});
  const [modal, setModal] = useState<ModalState | null>(null);
  const [toast, setToast] = useState<ToastState | null>(null);

  const [plan, setPlan] = useState<PlanResponse | null>(null);
  const [planLoading, setPlanLoading] = useState(false);
  const [applyBusy, setApplyBusy] = useState(false);
  const [planNotice, setPlanNotice] = useState<string | null>(null);
  const lastPlanReq = useRef<Record<string, unknown> | null>(null);
  const listRef = useRef<HTMLElement | null>(null);

  const toastTimer = useRef<number | null>(null);
  const pushToast = useCallback((text: string, txnId?: string) => {
    if (toastTimer.current !== null) window.clearTimeout(toastTimer.current);
    setToast({ id: Date.now() + Math.random(), text, txnId });
    toastTimer.current = window.setTimeout(() => setToast(null), txnId ? 9000 : 6000);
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
    document.documentElement.classList.toggle('dark', dark);
    try {
      localStorage.setItem(THEME_KEY, dark ? 'dark' : 'light');
    } catch {
      /* ignore storage restrictions */
    }
  }, [dark]);

  useEffect(() => {
    try {
      localStorage.setItem(VIEW_KEY, view);
    } catch {
      /* ignore */
    }
  }, [view]);

  useEffect(() => {
    try {
      localStorage.setItem(FAV_KEY, JSON.stringify(Array.from(favorites)));
    } catch {
      /* ignore */
    }
  }, [favorites]);

  useEffect(() => {
    document.body.classList.toggle('closed', closedDesktop);
    document.body.classList.toggle('mobile', mobileOpen);
  }, [closedDesktop, mobileOpen]);

  useEffect(() => {
    document.body.classList.toggle('detail-open', selectedSkill !== null);
    return () => {
      document.body.classList.remove('detail-open');
    };
  }, [selectedSkill]);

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
      if (e.key === 'Escape' && !modal) {
        if (mobileOpen) setMobileOpen(false);
        else if (selectedSkill) closeDetail();
      }
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [modal, mobileOpen, selectedSkill, closeDetail]);

  const baseOn = useCallback(
    (targetId: string, skillName: string): boolean => {
      if (!matrix) return false;
      const row = matrix.matrix_rows.find((r) => r.name === skillName);
      return cellMounted(row?.per_target[targetId]?.status);
    },
    [matrix],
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

  const toggleFavorite = useCallback((name: string) => {
    setFavorites((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });
  }, []);

  const buildPlanRequest = useCallback((): Record<string, unknown> => {
    if (!matrix) return { changes: [], link_mode: 'auto' };
    const byTarget = new Map<string, Array<[string, boolean]>>();
    for (const [key, val] of Object.entries(pending)) {
      const idx = key.indexOf('::');
      const tid = key.slice(0, idx);
      const name = key.slice(idx + 2);
      if (val === baseOn(tid, name)) continue;
      const arr = byTarget.get(tid) ?? [];
      arr.push([name, val]);
      byTarget.set(tid, arr);
    }
    const libSet = new Set(matrix.library.map((s) => s.name));
    const changes = Array.from(byTarget.entries()).map(([tid, items]) => {
      const desiredLib = new Set(
        matrix.matrix_rows
          .filter((r) => r.in_library && baseOn(tid, r.name))
          .map((r) => r.name),
      );
      const removeSkills = new Set<string>();
      for (const [name, val] of items) {
        if (libSet.has(name)) {
          if (val) desiredLib.add(name);
          else desiredLib.delete(name);
        } else if (!val) {
          removeSkills.add(name);
        }
      }
      return {
        target_id: tid,
        skills: Array.from(desiredLib).sort(),
        remove_skills: Array.from(removeSkills).sort(),
        prune_managed: false,
        link_mode: 'auto',
      };
    });
    return { changes, link_mode: 'auto' };
  }, [matrix, pending, baseOn]);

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
    const reqPayload = buildPlanRequest();
    setModal({ type: 'preview' });
    setPlan(null);
    void fetchPlan(reqPayload);
  }, [stagedCount, buildPlanRequest, fetchPlan]);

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
      pushToast('更改已应用', res.txn_id);
    } catch (err) {
      if (errorStatus(err) === 409 || errorCode(err) === 'stale_plan') {
        await fetchPlan(
          lastPlanReq.current!,
          '有应用在预览后发生了变化。已为你刷新最新预览，请确认后再应用。',
        );
      } else {
        setPlanNotice(`应用未完成：${errorMessage(err)}`);
        await refreshMatrix().catch(() => {});
      }
    } finally {
      setApplyBusy(false);
    }
  }, [plan, fetchPlan, pushToast, refreshMatrix]);

  const undoTxn = useCallback(
    async (txnId: string) => {
      try {
        const res = await apiCall<UndoResponse>('POST', '/api/undo', { txn_id: txnId });
        if (res.matrix) setMatrix(res.matrix);
        else await refreshMatrix();
        if (res.undone) pushToast('已撤销上一次更改');
        else {
          const n = res.skipped_external_changes?.length ?? 0;
          pushToast(`已恢复大部分更改（${n} 项因外部修改保留原状）`);
        }
      } catch (err) {
        pushToast(`撤销未完成：${errorMessage(err)}`);
      }
    },
    [pushToast, refreshMatrix],
  );

  const libraryNames = useMemo(() => (matrix ? matrix.library.map((s) => s.name) : []), [matrix]);
  const libMap = useMemo(() => {
    const m = new Map<string, MatrixResponse['library'][number]>();
    if (matrix) for (const s of matrix.library) m.set(s.name, s);
    return m;
  }, [matrix]);

  const localTargets = useMemo(() => (matrix ? matrix.targets.filter((t) => !t.cloud) : []), [matrix]);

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

  const activeCollection = section.startsWith('col:')
    ? state.collections.find((c) => `col:${c.name}` === section)
    : undefined;

  let sectionNames: string[] = [];
  if (section === 'library') sectionNames = libraryNames;
  else if (section === 'favorites') sectionNames = libraryNames.filter((n) => favorites.has(n));
  else if (activeCollection) sectionNames = activeCollection.skills.filter((n) => libMap.has(n));

  const filterTargetId = targetFilter === '-1' || targetFilter === '__manage' ? null : targetFilter;

  const pageTitle =
    section === 'library' ? '技能库' : section === 'favorites' ? '我的收藏' : activeCollection?.name || '技能库';

  const enabledCountOn = (name: string): number =>
    localTargets.filter((t) => baseOn(t.id, name)).length;
  const enabledNamesOn = (name: string): string[] =>
    localTargets.filter((t) => baseOn(t.id, name)).map((t) => t.label);

  const listFilteredNames = sectionNames.filter((name) => {
    if (tab === 0) return true;
    const on = filterTargetId
      ? isOn(filterTargetId, name)
      : localTargets.some((t) => isOn(t.id, name));
    return tab === 1 ? on : !on;
  });

  const matrixTargetCols = (() => {
    if (filterTargetId) return matrix.targets.filter((t) => t.id === filterTargetId);
    return showCloudCols ? matrix.targets : localTargets;
  })();

  const extraInstalledCount = matrix.matrix_rows.filter((r) => !r.in_library).length;
  const matrixRows = listFilteredNames
    .map((n) => ({ name: n, inLibrary: libMap.has(n) }))
    .concat(
      view === 'matrix' && tab === 0 && showExtraInstalled
        ? matrix.matrix_rows
            .filter((r) => !r.in_library)
            .map((r) => ({ name: r.name, inLibrary: false }))
        : [],
    );

  function jump(nextSection: string) {
    setSection(nextSection);
    setTab(0);
    setTargetFilter('-1');
    setMobileOpen(false);
    setSelectedSkill(null);
  }

  const gridCols = `minmax(190px, 1fr) repeat(${Math.max(1, matrixTargetCols.length)}, 110px)`;
  const gridMinWidth = `${210 + Math.max(1, matrixTargetCols.length) * 110}px`;

  const toggleSidebar = () => {
    if (window.matchMedia('(max-width: 760px)').matches) setMobileOpen((o) => !o);
    else setClosedDesktop((c) => !c);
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
          <div className="group" style={{ gap: 0 }}>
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
            <button type="button" className="icon" aria-label="收起侧栏" onClick={toggleSidebar}>
              <Icon name="side" />
            </button>
          </div>
        </div>
        <nav aria-label="主导航">
          <button type="button" onClick={() => setModal({ type: 'new-skill' })}>
            <Icon name="plus" />
            <span className="nav-label">添加技能</span>
          </button>
          <button
            type="button"
            className={section === 'library' ? 'sel' : ''}
            onClick={() => jump('library')}
          >
            <Icon name="lib" />
            <span className="nav-label">技能库</span>
          </button>
          <button
            type="button"
            className={section === 'favorites' ? 'sel' : ''}
            onClick={() => jump('favorites')}
          >
            <Icon name="star" />
            <span className="nav-label">我的收藏</span>
          </button>
          <button type="button" onClick={() => setModal({ type: 'targets' })}>
            <Icon name="box" />
            <span className="nav-label">应用与目录</span>
          </button>
          <h3>
            <span>分组</span>
            <button
              type="button"
              className="icon"
              aria-label="新建分组"
              title="新建分组"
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
                onClick={() => jump(key)}
                title={c.description || c.name}
              >
                <Icon name="folder" />
                <span className="nav-label">{c.name}</span>
              </button>
            );
          })}
        </nav>
        <footer>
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
              onClick={() => setDark((d) => !d)}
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

        <div className="wrap wrap-pad">
          <header className="topbar">
            <h1>
              {pageTitle}
              <small>{view === 'matrix' ? matrixRows.length : listFilteredNames.length}</small>
            </h1>
            <div className="group" style={{ gap: 3 }}>
              <button
                type="button"
                className={`icon${view === 'list' ? ' sel' : ''}`}
                title="列表视图"
                aria-label="列表视图"
                onClick={() => setView('list')}
              >
                <Icon name="list" />
              </button>
              <button
                type="button"
                className={`icon${view === 'matrix' ? ' sel' : ''}`}
                title="矩阵视图"
                aria-label="矩阵视图"
                onClick={() => setView('matrix')}
              >
                <Icon name="grid" />
              </button>
            </div>
          </header>

          <div className="tools">
            <div className="group">
              {['全部', '已启用', '未启用'].map((label, i) => (
                <button
                  type="button"
                  key={label}
                  className={`tab${tab === i ? ' sel' : ''}`}
                  onClick={() => setTab(i)}
                >
                  {label}
                </button>
              ))}
            </div>
            <div className="group">
              <label className="filter">
                <select
                  aria-label="筛选应用"
                  value={targetFilter}
                  onChange={(e) => {
                    if (e.target.value === '__manage') setModal({ type: 'targets' });
                    else setTargetFilter(e.target.value);
                  }}
                >
                  <option value="-1">全部应用</option>
                  {matrix.targets.map((t) => (
                    <option key={t.id} value={t.id}>
                      {t.cloud ? `${t.label}（云端）` : t.label}
                    </option>
                  ))}
                  <option value="__manage">管理应用与目录…</option>
                </select>
                <Icon name="down" />
              </label>
            </div>
          </div>

          {view === 'list' ? (
            <section
              aria-label="技能列表"
              ref={listRef}
              onKeyDown={(e) => {
                if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
                const container = listRef.current;
                if (!container) return;
                const items = Array.from(container.querySelectorAll<HTMLElement>('.row .desc'));
                const idx = items.indexOf(document.activeElement as HTMLElement);
                if (idx < 0) return;
                e.preventDefault();
                const nextIdx = e.key === 'ArrowDown' ? Math.min(items.length - 1, idx + 1) : Math.max(0, idx - 1);
                items[nextIdx]?.focus();
              }}
            >
              {listFilteredNames.length > 0 ? (
                listFilteredNames.map((name) => {
                  const lib = libMap.get(name);
                  const desc = lib?.description || '这个技能尚未添加说明。';
                  const fav = favorites.has(name);
                  const countLabel = filterTargetId
                    ? isOn(filterTargetId, name)
                      ? '已启用'
                      : '未启用'
                    : enabledCountOn(name)
                      ? `${enabledCountOn(name)} 个应用`
                      : '未启用';
                  const infoTargets = filterTargetId
                    ? matrix.targets.find((t) => t.id === filterTargetId)?.label ?? ''
                    : enabledNamesOn(name).join('、');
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
                        <b>{name}</b>
                        <small>{desc}</small>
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
                    : '这里暂时没有符合条件的技能。'}
                </div>
              )}
            </section>
          ) : (
            <section className="grid" aria-label="技能矩阵">
              <div className="matrix-head" style={{ gridTemplateColumns: gridCols, minWidth: gridMinWidth }}>
                <span>技能</span>
                {matrixTargetCols.map((t) => (
                  <span key={t.id}>{t.label}</span>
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
                        <b style={{ fontWeight: 600 }}>{name}</b>
                        {!inLibrary ? <small>仅本机安装，未加入技能库</small> : null}
                      </button>
                      {matrixTargetCols.map((t) => {
                        const on = isOn(t.id, name);
                        const staged = isStaged(t.id, name);
                        return (
                          <button
                            type="button"
                            key={t.id}
                            className={`cell${on ? ' active' : ''}${staged ? ' staged' : ''}`}
                            aria-label={`${name} 在 ${t.label}`}
                            aria-pressed={on}
                            title={`${name} · ${t.label}（点击切换，预览后生效）`}
                            onClick={() => togglePending(t.id, name)}
                          >
                            <Icon name={on ? 'yes' : 'no'} />
                          </button>
                        );
                      })}
                    </div>
                  );
                })
              ) : (
                <div className="empty">这里暂时没有符合条件的技能</div>
              )}
              <p className="matrix-foot">
                勾选表示已启用。点击方格只加入待变更，预览确认后才会写入磁盘。
                {matrix.summary.updates_pending > 0
                  ? ` 有 ${matrix.summary.updates_pending} 个技能在某些应用中的版本与技能库不同。`
                  : ''}
              </p>
              <div className="group" style={{ gap: 18, flexWrap: 'wrap' }}>
                <button type="button" className="link-btn" onClick={() => setShowCloudCols((s) => !s)}>
                  {showCloudCols ? '隐藏云端导出列' : '显示云端导出列'}
                </button>
                {extraInstalledCount > 0 ? (
                  <button type="button" className="link-btn" onClick={() => setShowExtraInstalled((s) => !s)}>
                    {showExtraInstalled ? '隐藏未加入技能库的本机项' : `查看本机未入库的 ${extraInstalledCount} 项`}
                  </button>
                ) : null}
              </div>
            </section>
          )}

          {view === 'list' && activeCollection ? (
            <div className="group" style={{ marginTop: 20, justifyContent: 'space-between', display: 'flex' }}>
              <span className="hint" style={{ marginTop: 0 }}>
                {activeCollection.description || '分组保存在本地配置文件中，不会移动或复制技能目录。'}
              </span>
              <button
                type="button"
                className="link-btn"
                onClick={async () => {
                  try {
                    await apiCall('POST', '/api/collections/delete', { name: activeCollection.name });
                    jump('library');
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
        </div>
      </main>

      {selectedSkill ? (
        <DetailDrawer
          name={selectedSkill}
          matrix={matrix}
          isOn={isOn}
          isStaged={isStaged}
          onToggle={togglePending}
          isFavorite={favorites.has(selectedSkill)}
          onToggleFavorite={() => toggleFavorite(selectedSkill)}
          onExport={(skillName) => setModal({ type: 'export', initialSkill: skillName })}
          onClose={() => closeDetail()}
        />
      ) : null}

      {stagedCount > 0 ? (
        <div className="stage-dock" role="region" aria-label="待应用的更改">
          <span className="dock-count">{stagedCount} 项待变更</span>
          <span className="dock-sub">涉及 {stagedTargetCount} 个应用</span>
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
          onCreated={async (created) => {
            setModal(null);
            setSection('library');
            setTab(0);
            setTargetFilter('-1');
            await refreshAll();
            setSelectedSkill(created);
            pushToast(`已创建技能 ${created}`);
          }}
        />
      ) : null}

      {modal?.type === 'collection' ? (
        <NewCollectionDialog
          defaultSkills={listFilteredNames.length > 0 ? listFilteredNames.filter((n) => libMap.has(n)) : libraryNames}
          onClose={() => setModal(null)}
          onSaved={async (name) => {
            setModal(null);
            await refreshAll();
            setSection(`col:${name}`);
            setTab(0);
            setTargetFilter('-1');
            setSelectedSkill(null);
            pushToast('已保存分组');
          }}
        />
      ) : null}

      {modal?.type === 'export' ? (
        <ExportDialog matrix={matrix} initialSkill={modal.initialSkill} onClose={() => setModal(null)} />
      ) : null}

      {modal?.type === 'targets' ? (
        <TargetsDialog matrix={matrix} state={state} onClose={() => setModal(null)} onChanged={refreshAll} />
      ) : null}

      {modal?.type === 'search' ? (
        <SearchDialog
          matrix={matrix}
          dark={dark}
          view={view}
          onOpenSkill={(name) => {
            setModal(null);
            setSelectedSkill(name);
          }}
          onAction={(action) => {
            if (action === 'toggle-view') {
              setView((v) => (v === 'matrix' ? 'list' : 'matrix'));
              setModal(null);
            } else if (action === 'toggle-dark') {
              setDark((d) => !d);
              setModal(null);
            } else if (action === 'new-skill') {
              setModal({ type: 'new-skill' });
            } else if (action === 'export') {
              setModal({ type: 'export' });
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
            {toast.txnId ? (
              <button
                type="button"
                onClick={() => {
                  const id = toast.txnId!;
                  setToast(null);
                  void undoTxn(id);
                }}
              >
                撤销
              </button>
            ) : null}
          </div>
        </div>
      ) : null}
    </>
  );
}

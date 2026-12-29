import { Icon } from './icons';
import type { CompatibilityInfo, CompatibilityItem, DiffLine } from './types';

/**
 * Small, keyboard-focusable "?" anchor that replaces multi-sentence explanations.
 * Plain-language text lives in a tooltip (hover / focus / touch-tap), and never
 * toggles an enclosing <details> or triggers row clicks.
 */
export function HelpDot({
  text,
  align = 'left',
  className = '',
}: {
  text: string;
  align?: 'left' | 'right';
  className?: string;
}) {
  return (
    <span
      role="img"
      tabIndex={0}
      aria-label={text}
      data-tip={text}
      className={`help-dot tip tip-b ${align === 'right' ? 'tip-end' : 'tip-start'}${className ? ` ${className}` : ''}`}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
    >
      <span aria-hidden="true">?</span>
    </span>
  );
}

/** Stacked mini coverage bar: ink = in sync, terracotta = version differs, track = off. */
export function CoverageBar({ total, on, drift = 0 }: { total: number; on: number; drift?: number }) {
  const denom = Math.max(total, 1);
  const safeDrift = Math.max(0, Math.min(drift, on));
  const synced = Math.max(0, on - safeDrift);
  const label = `已启用 ${on} / ${total} 个技能${safeDrift > 0 ? `，其中 ${safeDrift} 个与库版本不同` : ''}`;
  return (
    <span className="cov" title={label}>
      <span className="cov-track" aria-hidden="true">
        <i className="cov-fill" style={{ width: `${(synced / denom) * 100}%` }} />
        <i className="cov-drift" style={{ width: `${(safeDrift / denom) * 100}%` }} />
      </span>
      <span className="cov-num">
        {on}
        <small>/{total}</small>
      </span>
    </span>
  );
}

/** Two or more app labels merging into one physical folder — drawn, not described in a paragraph. */
export function ShareDiagram({ mainLabel, subLabels }: { mainLabel: string; subLabels: string[] }) {
  return (
    <div
      className="share-map"
      title="这些应用指向同一个物理技能文件夹：开关只执行一次磁盘写入，但会同时影响它们。停用只解除挂载，原件移入本地备份可恢复。"
    >
      <div className="sd-nodes">
        <span className="sd-node">{mainLabel}</span>
        {subLabels.map((s) => (
          <span className="sd-node" key={s}>
            {s}
          </span>
        ))}
      </div>
      <svg className="sd-merge" viewBox="0 0 42 40" aria-hidden="true">
        <path d="M2 10H14Q21 10 21 20H36M2 30H14Q21 30 21 20M33 16.5L37.5 20L33 23.5" />
      </svg>
      <span className="sd-dest">
        <Icon name="folder" />
        <b>同一目录</b>
      </span>
      <span className="sd-foot">改一边 = 改两边 · 只写一次</span>
    </div>
  );
}

interface EnvLevelInfo {
  short: string;
  tone: 'ok' | 'warn' | 'off' | 'idle';
  tip: string;
}

export function envLevelInfo(level: string | undefined, kind: 'local' | 'cloud' | 'chat'): EnvLevelInfo {
  if (kind === 'local') {
    if (level === 'full') return { short: '可用', tone: 'ok', tip: '本地应用可运行全部指令与脚本（静态检查）' };
    if (level === 'partial') return { short: '部分', tone: 'warn', tip: '本地应用可用说明文字，部分脚本需额外依赖或处理' };
    if (level === 'unsupported') return { short: '受限', tone: 'off', tip: '本地环境存在明确限制' };
  } else if (kind === 'cloud') {
    if (level === 'full') return { short: '可运行', tone: 'ok', tip: '云端代码沙箱可运行全部脚本（静态检查）' };
    if (level === 'partial') return { short: '部分', tone: 'warn', tip: '云端代码环境只预验证 Python 脚本，非 Python 或受限脚本导出时会省略' };
    if (level === 'unsupported') return { short: '受限', tone: 'off', tip: '云端代码环境受限较多' };
  } else {
    if (level === 'full') return { short: '可用', tone: 'ok', tip: '纯对话环境可直接使用文字指令' };
    if (level === 'partial' || level === 'unsupported') {
      return { short: '仅文字', tone: 'off', tip: '纯对话环境不能执行脚本，只导出文字指令与说明' };
    }
  }
  return { short: '…', tone: 'idle', tip: '正在检查静态兼容性' };
}

export function EnvStatusBadge({
  level,
  kind,
  label,
}: {
  level?: string;
  kind: 'local' | 'cloud' | 'chat';
  label: string;
}) {
  const info = envLevelInfo(level, kind);
  return (
    <span className="env-pill" title={`${label}：${info.tip}`}>
      <i className={`env-dot ${info.tone}`} aria-hidden="true" />
      <span className="env-name">{label}</span>
      <b>{info.short}</b>
    </span>
  );
}

export function EnvPills({ compat }: { compat?: CompatibilityInfo }) {
  return (
    <span className="env-pills" aria-label="环境兼容性概览">
      <EnvStatusBadge kind="local" label="本地" level={compat?.local_harness} />
      <EnvStatusBadge kind="cloud" label="云端" level={compat?.cloud_code_execution} />
      <EnvStatusBadge kind="chat" label="对话" level={compat?.chat_only} />
    </span>
  );
}

export function degradationShort(d: CompatibilityItem): string {
  switch (d.reason_code) {
    case 'scripts_not_executable':
      return '对话环境不执行脚本，只保留说明';
    case 'script_runtime_unverified_in_cloud_sandbox':
      return '云端预验证脚本为 Python，此脚本将省略';
    case 'local_path_dependency':
      return '引用本机路径，云端不存在';
    case 'external_network_dependency':
      return '依赖外网访问，云端可能受限';
    default:
      return d.reason_code || '导出时省略';
  }
}

/** Visual content inside a matrix cell: main mark + corner dot / chain / staged badge. */
export function CellContent({
  on,
  status,
  staged,
  isCloud,
}: {
  on: boolean;
  status?: string;
  staged: boolean;
  isCloud: boolean;
}) {
  return (
    <span className="cell-inner" aria-hidden="true">
      {on ? (
        isCloud ? (
          <Icon name="export" />
        ) : (
          <Icon name="yes" />
        )
      ) : !staged && status === 'broken_link' ? (
        <span className="cell-bang">!</span>
      ) : (
        <Icon name="no" />
      )}
      {staged ? (
        <span className={`cell-badge ${on ? 'add' : 'del'}`}>{on ? '+' : '−'}</span>
      ) : on && status === 'drifted' ? (
        <span className="cell-drift-dot" />
      ) : on && status === 'linked_shared' && !isCloud ? (
        <Icon name="link" className="cell-link-mark" />
      ) : null}
    </span>
  );
}

export function cellTooltipText(opts: {
  name: string;
  targetLabel: string;
  on: boolean;
  status?: string;
  staged: boolean;
  isCloud: boolean;
}): string {
  const { name, targetLabel, on, status, staged, isCloud } = opts;
  let state: string;
  if (isCloud) state = on ? '已放入本地暂存导出目录' : '未暂存导出';
  else if (status === 'broken_link' && on) state = '链接已失效（点击修复为有效挂载）';
  else if (!on) state = '未启用';
  else if (status === 'drifted') state = '已启用，但版本与技能库不同（开关保持不动，更新需明确同步）';
  else if (status === 'linked_shared') state = '已启用（链接或共用目录）';
  else if (status === 'not_in_library') state = '本机已安装，但未加入技能库';
  else state = '已启用，与技能库一致';
  const action = staged ? `当前已暂存改为「${on ? '开启' : '关闭'}」，点击可撤销暂存` : '点击切换（加入批量预览）';
  return `${name} · ${targetLabel}：${state}。${action}`;
}

export function MatrixLegend() {
  return (
    <div className="matrix-legend" aria-label="矩阵图例">
      <span className="ml-item">
        <i className="ml-sample">
          <Icon name="yes" />
        </i>
        已同步
      </span>
      <span className="ml-item">
        <i className="ml-sample has-dot">
          <Icon name="yes" />
          <em className="ml-dot" />
        </i>
        版本不同
      </span>
      <span className="ml-item">
        <i className="ml-sample has-link">
          <Icon name="yes" />
          <Icon name="link" className="ml-link-ic" />
        </i>
        链接/共用
      </span>
      <span className="ml-item">
        <i className="ml-sample">
          <Icon name="no" />
        </i>
        未启用
      </span>
      <span className="ml-item">
        <i className="ml-sample staged-sample">+</i>
        待预览
      </span>
      <span className="ml-tail">批量修改在预览确认后统一写入</span>
    </div>
  );
}

export function DiffStat({ diff }: { diff?: DiffLine[] }) {
  if (!diff || diff.length === 0) return null;
  const add = diff.filter((d) => d.kind === '+').length;
  const del = diff.filter((d) => d.kind === '-').length;
  const total = add + del;
  if (total === 0) return null;
  return (
    <span className="diffstat" title={`新增 ${add} 行，删除 ${del} 行`}>
      <span className="ds-add" style={add === 0 ? { opacity: 0.4 } : undefined}>
        +{add}
      </span>
      <span className="ds-bar" aria-hidden="true">
        <i className="ds-a" style={{ width: `${(add / total) * 100}%` }} />
        <i className="ds-d" style={{ width: `${(del / total) * 100}%` }} />
      </span>
      <span className="ds-del" style={del === 0 ? { opacity: 0.4 } : undefined}>
        −{del}
      </span>
    </span>
  );
}

import { useEffect, useRef, useState } from 'react';
import { APP_VERSION, type MatrixResponse } from './types';
import { Switch, copyText } from './components';
import { Icon } from './icons';
import type { UiPrefs } from './model';

interface Props {
  prefs: UiPrefs;
  onChangePrefs: (next: Partial<UiPrefs>) => void;
  matrix: MatrixResponse;
  onClose: () => void;
  onOpenTargets: () => void;
  onDiscoverTargets: () => Promise<void>;
  onNotify: (msg: string) => void;
}

type Category = 'general' | 'editor' | 'apps' | 'shortcuts';

const CATEGORIES: Array<{ id: Category; label: string; icon: 'gear' | 'pen' | 'box' | 'terminal'; keywords: string }> = [
  { id: 'general', label: '通用', icon: 'gear', keywords: '外观 主题 深色 浅色 开发者 界面 默认' },
  { id: 'editor', label: '编辑器', icon: 'pen', keywords: '编辑 保存 预览 分栏 备份 未保存' },
  { id: 'apps', label: '应用与目录', icon: 'box', keywords: '应用 目录 共享 挂载 发现 导入' },
  { id: 'shortcuts', label: '快捷键与集成', icon: 'terminal', keywords: '快捷键 MCP CLI 集成 命令 键盘' },
];

export function SettingsDialog({
  prefs,
  onChangePrefs,
  matrix,
  onClose,
  onOpenTargets,
  onDiscoverTargets,
  onNotify,
}: Props) {
  const [category, setCategory] = useState<Category>('general');
  const [query, setQuery] = useState('');
  const [discovering, setDiscovering] = useState(false);
  const ref = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const el = ref.current;
    if (el && !el.open) el.showModal();
    return () => {
      if (el && el.open) el.close();
    };
  }, []);

  const q = query.trim().toLowerCase();
  const catMatch = (c: (typeof CATEGORIES)[number]) =>
    !q || `${c.label} ${c.keywords}`.toLowerCase().includes(q);

  const visibleCategories = CATEGORIES.filter(catMatch);
  const activeCat = visibleCategories.some((c) => c.id === category) ? category : (visibleCategories[0]?.id ?? category);

  const rowMatches = (text: string) => !q || text.toLowerCase().includes(q);

  const mcpConfig = JSON.stringify(
    { mcpServers: { organon: { command: 'organon', args: ['mcp', '--root', '.', '--library', './my-skills'] } } },
    null,
    2,
  );

  const sharedCount = matrix.shared_directories?.length ?? 0;

  return (
    <dialog
      ref={ref}
      className="dialog-settings"
      aria-label="设置"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onMouseDown={(e) => {
        const el = ref.current;
        if (!el || e.target !== el) return;
        const r = el.getBoundingClientRect();
        if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) onClose();
      }}
    >
      <div className="settings-layout">
        <div className="settings-rail">
          <div className="settings-search-wrap">
            <input
              className="settings-search"
              value={query}
              placeholder="搜索设置"
              aria-label="搜索设置"
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          <div className="settings-cats">
            {visibleCategories.map((c) => (
              <button
                type="button"
                key={c.id}
                className={`settings-cat${activeCat === c.id ? ' sel' : ''}`}
                onClick={() => setCategory(c.id)}
              >
                <Icon name={c.icon} />
                <span>{c.label}</span>
              </button>
            ))}
            {visibleCategories.length === 0 ? (
              <p className="muted" style={{ padding: '10px 12px', fontSize: 13.5 }}>
                没有匹配的设置项
              </p>
            ) : null}
          </div>
          <div className="settings-version muted">Organon {APP_VERSION}</div>
        </div>

        <div className="settings-main">
          <div className="settings-main-head">
            <h2>{CATEGORIES.find((c) => c.id === activeCat)?.label}</h2>
            <button type="button" className="icon" aria-label="关闭设置" onClick={onClose}>
              <Icon name="x" />
            </button>
          </div>

          {activeCat === 'general' ? (
            <section>
              <p className="settings-sub">同一套核心，按你习惯的深度展开。普通使用无需改动这里的任何开关。</p>

              <div className="setting-row col-row">
                <div className="setting-title-block">
                  <strong>显示开发者详情</strong>
                  <small>开启后，默认展开挂载方式、内容哈希、token 估算与 MCP 接入，并在列表中显示包体规模提示。</small>
                </div>
                <div className="seg-group" role="group" aria-label="开发者详情开关">
                  <button
                    type="button"
                    className={`seg-btn${!prefs.developerDetails ? ' sel' : ''}`}
                    onClick={() => onChangePrefs({ developerDetails: false })}
                  >
                    简洁展示
                  </button>
                  <button
                    type="button"
                    className={`seg-btn${prefs.developerDetails ? ' sel' : ''}`}
                    onClick={() => onChangePrefs({ developerDetails: true })}
                  >
                    开发者详情
                  </button>
                </div>
              </div>

              {rowMatches('主题外观 深色 浅色 跟随系统') ? (
                <div className="setting-row">
                  <div className="setting-title-block">
                    <strong>主题外观</strong>
                    <small>浅色、深色或跟随系统外观</small>
                  </div>
                  <div className="seg-group" role="group" aria-label="主题外观">
                    {(
                      [
                        ['light', '浅色'],
                        ['dark', '深色'],
                        ['system', '跟随系统'],
                      ] as const
                    ).map(([v, label]) => (
                      <button
                        type="button"
                        key={v}
                        className={`seg-btn${prefs.themeMode === v ? ' sel' : ''}`}
                        onClick={() => onChangePrefs({ themeMode: v })}
                      >
                        {label}
                      </button>
                    ))}
                  </div>
                </div>
              ) : null}

              {rowMatches('默认视图 列表 矩阵') ? (
                <div className="setting-row">
                  <div className="setting-title-block">
                    <strong>默认打开视图</strong>
                    <small>列表适合日常浏览和编写，矩阵适合批量开关多个应用</small>
                  </div>
                  <div className="seg-group" role="group" aria-label="默认视图">
                    <button
                      type="button"
                      className={`seg-btn${prefs.defaultView === 'list' ? ' sel' : ''}`}
                      onClick={() => onChangePrefs({ defaultView: 'list' })}
                    >
                      列表
                    </button>
                    <button
                      type="button"
                      className={`seg-btn${prefs.defaultView === 'matrix' ? ' sel' : ''}`}
                      onClick={() => onChangePrefs({ defaultView: 'matrix' })}
                    >
                      矩阵
                    </button>
                  </div>
                </div>
              ) : null}
            </section>
          ) : null}

          {activeCat === 'editor' ? (
            <section>
              <p className="settings-sub">技能文本在本地直接编辑 SKILL.md 与包内参考文件，保存前自动备份。</p>
              {rowMatches('默认分栏预览 编辑器') ? (
                <div className="setting-row">
                  <div className="setting-title-block">
                    <strong>宽屏默认分栏预览</strong>
                    <small>打开编辑器时同时显示 Markdown 正文和排版后的预览</small>
                  </div>
                  <Switch
                    checked={prefs.editorSplit}
                    label="宽屏默认分栏预览"
                    onChange={() => onChangePrefs({ editorSplit: !prefs.editorSplit })}
                  />
                </div>
              ) : null}
              {rowMatches('离开确认 未保存') ? (
                <div className="setting-row">
                  <div className="setting-title-block">
                    <strong>离开前确认未保存修改</strong>
                    <small>有未保存草稿时返回或切换页面，先询问保存或放弃</small>
                  </div>
                  <Switch
                    checked={prefs.confirmUnsaved}
                    label="离开前确认未保存修改"
                    onChange={() => onChangePrefs({ confirmUnsaved: !prefs.confirmUnsaved })}
                  />
                </div>
              ) : null}
              <div className="setting-row">
                <div className="setting-title-block">
                  <strong>自动备份与版本记录</strong>
                  <small>每次保存都把旧版本完整备份到本地，可在「版本记录」随时恢复；恢复也会先备份当前版。</small>
                </div>
                <span className="muted">始终开启</span>
              </div>
            </section>
          ) : null}

          {activeCat === 'apps' ? (
            <section>
              <p className="settings-sub">
                当前配置了 {matrix.targets.length} 个目标（本地 {matrix.targets.filter((t) => !t.cloud).length} 个，云端导出 {matrix.targets.filter((t) => t.cloud).length} 个）。
              </p>
              <div className="setting-row">
                <div className="setting-title-block">
                  <strong>应用与存储目录</strong>
                  <small>添加或移除应用目标；移除只从列表拿掉，从不删除磁盘文件。</small>
                </div>
                <button type="button" className="secondary-btn" onClick={onOpenTargets}>
                  管理应用与目录
                </button>
              </div>
              <div className="setting-row">
                <div className="setting-title-block">
                  <strong>自动发现本机应用</strong>
                  <small>检查常见 agent harness 的技能目录（含 OpenCode 的 skill / skills 路径变体）。</small>
                </div>
                <button
                  type="button"
                  className="secondary-btn"
                  disabled={discovering}
                  onClick={async () => {
                    setDiscovering(true);
                    try {
                      await onDiscoverTargets();
                    } finally {
                      setDiscovering(false);
                    }
                  }}
                >
                  {discovering ? '正在检查…' : '立即检查'}
                </button>
              </div>
              {sharedCount > 0 ? (
                <div className="message">
                  检测到 {sharedCount} 组目标指向同一个物理目录（例如通过 Junction 指向共享的 .agents 目录）。在界面上它们已合并为一个存储单元，开关只执行一次物理变更。
                </div>
              ) : null}
            </section>
          ) : null}

          {activeCat === 'shortcuts' ? (
            <section>
              <p className="settings-sub">键盘操作与给 AI 客户端调用的只读接口。</p>
              <div className="shortcut-table">
                {[
                  ['Ctrl / ⌘ K', '搜索技能与快捷指令'],
                  ['Ctrl S', '在编辑器中保存技能'],
                  ['Ctrl ,', '打开设置'],
                  ['Esc', '关闭详情抽屉或弹窗'],
                  ['↑ / ↓', '在列表行间移动焦点'],
                ].map(([k, desc]) => (
                  <div className="setting-row" key={k}>
                    <div className="setting-title-block">
                      <strong style={{ fontWeight: 500 }}>{desc}</strong>
                    </div>
                    <kbd className="kbd">{k}</kbd>
                  </div>
                ))}
              </div>

              {prefs.developerDetails ? (
                <McpBlock mcpConfig={mcpConfig} onNotify={onNotify} />
              ) : (
                <details style={{ marginTop: 18 }}>
                  <summary>查看 MCP 接入配置（供 AI Agent 只读调用）</summary>
                  <McpBlock mcpConfig={mcpConfig} onNotify={onNotify} />
                </details>
              )}
            </section>
          ) : null}
        </div>
      </div>
    </dialog>
  );
}

function McpBlock({ mcpConfig, onNotify }: { mcpConfig: string; onNotify: (msg: string) => void }) {
  return (
    <div style={{ marginTop: 12 }}>
      <p className="muted" style={{ fontSize: 14, lineHeight: 1.7 }}>
        把下面的 JSON 加入支持 MCP 的客户端配置（如 Claude Code、Codex 或 OpenCode），把路径换成你的技能库目录即可让 AI 查询与读取技能：
      </p>
      <pre className="diff-block mono">{mcpConfig}</pre>
      <button
        type="button"
        className="secondary-btn"
        onClick={() => {
          copyText(mcpConfig);
          onNotify('已复制 MCP 配置 JSON');
        }}
      >
        复制 MCP 配置
      </button>
      <p className="muted" style={{ fontSize: 13, marginTop: 10 }}>
        安全边界：MCP 只开放只读工具（搜索、读取技能、矩阵、审计、统计等），刻意不提供改写目标目录、导出或推送的工具。卸载 Organon 后你的技能文件夹和标准格式依然完整独立。
      </p>
    </div>
  );
}

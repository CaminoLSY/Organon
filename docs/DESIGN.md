# Design Principles

Calm, warm, precise. Complex underneath, simple on the surface. 安静、精致、专业，底层可以复杂，表面必须简单。

## Core principles

- Give each screen one clear purpose.
- Prioritize content, typography and whitespace.
- Use neutral surfaces and one restrained accent color.
- Reveal technical details on demand.
- Avoid redundant labels, badges, cards and decoration.
- Keep common actions immediate and advanced actions discoverable.
- Make consequential changes explicit and reversible.
- Design light and dark themes with equal care.
- Preserve accessibility, keyboard navigation and responsive layouts.
- Remove any element that adds no meaningful information or utility.

## How Organon applies them

- **List first, matrix on demand; Library ≠ Apps**: opening Organon shows `技能库`, a plain editorial list answering what each skill is, what it does and in how many local physical storages it is installed. A skill library itself has no global enabled/disabled filter — enablement is only defined relative to a specific app, so `已启用 / 未启用` tabs appear only inside an app's page (or after picking a specific app filter). Normal states disappear; an anomaly line appears only while skills are out-of-sync. The `⊞` button switches to the batch `✓` / `–` matrix.
- **Progressive disclosure**: token estimates, SHA-256 hashes, link types, source paths and static audit output live inside `<details>` sections of the non-modal right skill detail drawer, never on the list page. The drawer only opens on demand (leaving the default screen a clean single column) and closes with `Esc` returning focus to the originating row. Cloud export mirrors are separated from verified local installs and never presented as verified-active apps.
- **Risk-proportional action, always reversible**: single-switch toggles inside an app page or detail drawer are immediate and reversible (apply through a backup transaction and show one-click `撤销`), never silently touching unrelated skills (`add_skills`/`remove_skills` only). Matrix batch edits stage into one quiet bottom floating dock (`预览变更` -> apply). Overwriting drifted content (`update_skills`), batch changes and external publish always preview/confirm first.
- **Never silent capability loss**: exports with incompatible scripts stop before writing any file and ask for explicit confirmation listing each omitted item.

## Visual grammar vs. prose (the Claude minimalism tradeoff)

Fewer words must never mean hidden meaning. Avoid the failure mode of ultra-minimal interfaces where mystery icons, bare status dots and hover-only affordances force newcomers to guess:

- **Short words anchor meaning; graphics carry relationships and proportions.** Replace multi-sentence explanations with a drawn diagram (`Claude Code ⇄ .agents → 同一目录`), a stacked coverage bar (`████████░░ 10/14`), a status glyph with corner marks, or an inline diffstat bar (`+8 ▮▮▯ −2`) — anchored by plain Chinese labels of 2–5 characters (`应用开关`, `版本不同`, `兼容性`, `本地暂存`).
- **Say labels once, not on every row.** Never repeat instructions like `上传后需在网页端确认` on every cloud row or explain the user's own psychology (`普通用户最常想的是…` — meta-commentary is banned). Put scope/caveats in one small section label + `?` tooltip, or in one quiet column legend (`MatrixLegend`).
- **Three redundant channels for status (shape + color + word).** Compatibility and matrix states combine shape (filled ink dot = available, terracotta dot = partial/drift attention, hollow ring = text-only/unavailable) with short words (`可用` / `部分` / `仅文字`) so color alone never carries meaning.
- **`?` is the universal lifeline for ordinary users.** Every place where explanation was trimmed leaves a small keyboard-focusable `HelpDot` (`?`) with a plain-Chinese sentence tooltip on hover/focus, plus native `title` sentences on dense matrix cells and list count badges. Power users get near-wordless calm; curious or new users always have a one-hover explanation without opening a manual.
- **Self-reading matrix.** Matrix cells distinguish in-sync (`✓`), version-differs (`✓` + terracotta dot), link/shared mount (`✓` + tiny chain corner mark), uninstalled (`–`), and staged edits (ring + `+`/`−` corner badge) — with a single-line visual legend above the grid and a full plain-language sentence in each cell's `title`.

## Skill Studio editor principles

- **Writing is first-class, not an afterthought**: editing a skill opens a dedicated full-page workspace (`← 返回` guarded by unsaved-draft protection), not a tiny modal. Users edit the skill's trigger description (with plain guidance that models choose skills from `description`) and Markdown body or reference/script text files via package file tabs.
- **Comfortable prose & code typography**: instructions use a clean readable `15.5px` prose face with `编辑 / 分栏 / 预览` modes and a quiet syntax toolbar for people who don't know Markdown; code/scripts use monospace `13.5px/1.7`. A small status bar reports lines and characters.
- **Preview is safe and offline**: preview renders Markdown to React elements with zero `innerHTML` and non-navigating links so a preview click never leaves the app or executes scripts.
- **Technical identifiers stay stable**: `name` (folder/stable ID) never changes during edit so link mounts never break. Display names (`显示名称`) are optional local aliases stored locally, never overwriting upstream skill files.

## Visual tokens

| Token | Light | Dark | Use |
|---|---|---|---|
| `--paper` | `#FFFEFA` | `#222220` | Main surface |
| `--side` | `#F6F5F0` | `#1B1B19` | Sidebar, hover fill, code blocks |
| `--ink` | `#252521` | `#EFEFEA` | Primary text, primary pill button |
| `--dim` | `#6B6B63` | `#AFAFA6` | Secondary text |
| `--line` | `#E9E8E1` | `#383835` | Hairline dividers |
| `--active` | `#E9E8E0` | `#383833` | Selected navigation pill, toggle track |
| `--accent` | `#A04B31` | `#EFAD8D` | Restrained terracotta accent: favorite star, focus ring, attention text only |

Typography:

- Brand wordmark `Organon`: Georgia serif (`26px` bold, tight letter-spacing), paired with a geometric ellipse-circle mark.
- Page title: `33px` (`27px` on narrow screens), weight `600`.
- Skill name: `17px`, weight `600`. Body text: `15px`. Navigation: `15px`. Secondary notes: `14px`; rare helper notes `13px`.
- Avoid 10–11px uppercase labels, multi-hue status pills and card boxes around every item; rows are separated by `1px` hairlines.

Fonts are system-local (Georgia + system sans-serif, system monospace for code inside detail views) so the app works fully offline under `default-src 'self'` CSP without fetching web fonts.

## Accessibility and offline guarantees

- Native `<dialog>` elements provide top-layer focus trapping and Escape handling; switches expose `role="switch"` and `aria-checked`; toggles expose `aria-pressed` where appropriate.
- `:focus-visible` uses a 2px outline in `var(--accent)`; `prefers-reduced-motion` disables transitions and entry animations.
- Responsive layout follows the sidebar collapse / mobile drawer pattern down to narrow phone viewports without horizontal scrolling.

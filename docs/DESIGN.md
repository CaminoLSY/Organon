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

- **List first, matrix on demand**: opening Organon shows `技能库`, a plain editorial list answering three questions per skill — what it is, what it does, and how many local apps it is enabled in. The `⊞` button switches to the professional `✓` / `–` matrix for batch management. Items installed on a machine but absent from the library and cloud staging columns stay hidden until requested.
- **Progressive disclosure**: token estimates, SHA-256 hashes, link types, source paths and static audit output live inside `<details>` sections of the non-modal right skill detail drawer, never on the list page. The drawer only opens on demand (leaving the default screen a clean single column) and closes with `Esc` returning focus to the originating row. Cloud export mirrors are separated from verified local installs and never presented as verified-active apps.
- **Explicit and reversible**: toggling a switch or a matrix cell only stages intent and raises one quiet bottom floating dock (`N 项待变更`, `放弃`, `预览变更`). `预览变更` summarizes changes in plain language with diffs collapsed behind `查看 SKILL.md 差异`; apply backs up before writing and offers one-click `撤销`.
- **Never silent capability loss**: exports with incompatible scripts stop before writing any file and ask for explicit confirmation listing each omitted item.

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

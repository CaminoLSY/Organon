import type { SVGProps } from 'react';

const PATHS = {
  side: 'M5 4H19Q21 4 21 6V18Q21 20 19 20H5Q3 20 3 18V6Q3 4 5 4M9 4V20',
  plus: 'M4 12H20M12 4V20',
  down: 'M6 9L12 15 18 9',
  next: 'M9 6L15 12 9 18',
  list: 'M8 5H21M8 12H21M8 19H21M3 5H4M3 12H4M3 19H4',
  grid: 'M4 4H10V10H4ZM14 4H20V10H14ZM4 14H10V20H4ZM14 14H20V20H14Z',
  moon: 'M20.5 14.5A9 9 0 0 1 9.5 3.5A9 9 0 1 0 20.5 14.5Z',
  sun: 'M17 12A5 5 0 1 1 7 12A5 5 0 1 1 17 12ZM12 2V4M12 20V22M2 12H4M20 12H22M5 5L6 6M18 18L19 19M5 19L6 18M18 6L19 5',
  search: 'M17 10A7 7 0 1 1 3 10A7 7 0 1 1 17 10ZM15 15L21 21',
  lib: 'M4 4V20M9 4V20M14 5L20 19',
  star: 'M12 2.7L15 8.8 21.6 9.7 16.8 14.4 18 21 12 17.8 6 21 7.2 14.4 2.4 9.7 9 8.8Z',
  folder: 'M3 6Q3 4 5 4H10L12 7H19Q21 7 21 9V18Q21 20 19 20H5Q3 20 3 18Z',
  x: 'M6 6L18 18M18 6L6 18',
  yes: 'M5 12L10 17 19 7',
  no: 'M9 12H15',
  export: 'M12 15V3M7 8L12 3 17 8M4 15V19Q4 21 6 21H18Q20 21 20 19V15',
  copy: 'M9 9H19Q20 9 20 10V20Q20 21 19 21H9Q8 21 8 20V10Q8 9 9 9ZM16 6V4Q16 3 15 3H5Q4 3 4 4V14Q4 15 5 15H7',
  gear: 'M12 15.5A3.5 3.5 0 1 0 12 8.5A3.5 3.5 0 1 0 12 15.5ZM19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z',
  undo: 'M4 10h11a5 5 0 0 1 0 10h-4M4 10l5-5M4 10l5 5',
  compass: 'M21 12A9 9 0 1 1 3 12A9 9 0 1 1 21 12ZM16 8L13.5 13.5 8 16 10.5 10.5Z',
  book: 'M12 6Q7 3 2 5V19Q7 17 12 20Q17 17 22 19V5Q17 3 12 6V20',
  pen: 'M3 21L4 16 17 3Q18 2 19 3L21 5Q22 6 21 7L8 20ZM15 5L19 9M12 21H21',
  flask: 'M9 3H15M10 3V10L4 19Q3 21 6 21H18Q21 21 20 19L14 10V3M7 15Q10 13 12 15T17 15',
  audit: 'M16 20H6Q4 20 4 18V5Q4 3 6 3H16Q18 3 18 5V10M8 8H14M8 12H11M13 16L16 19 22 12',
  plot: 'M3 3V21H21M7 16L11 10 15 13 21 5M17 5H21V9',
  proof: 'M5 5H20L10 20ZM7 10H17M10 20L7 16',
  data: 'M2 18H22M3 14L7 10 11 13 17 5 21 9M3 6H6',
  chart: 'M4 20H20M6 16V9M12 16V4M18 16V11',
  branch: 'M12 21V12M12 15Q12 10 5 8M5 8V3M2 6L5 3 8 6M12 12Q12 8 19 6V3M16 5L19 2 22 5',
  filter: 'M3 4H21L14 13V19L10 21V13ZM7 8H17',
  box: 'M12 2L22 7 12 12 2 7ZM2 12L12 17 22 12M2 17L12 22 22 17',
  review: 'M14 21H5V3H15L19 7V11M14 3V8H19M8 10H12M8 14H10M19 16A3.5 3.5 0 1 1 12 16A3.5 3.5 0 1 1 19 16ZM18 19L21 22',
  code: 'M8 6L2 12L8 18M16 6L22 12L16 18M14 4L10 20',
  terminal: 'M4 17L10 11L4 5M12 19H20',
  link: 'M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7',
  lock: 'M5 11h14v9H5zM8 11V7a4 4 0 0 1 8 0v4',
} as const;

export type IconName = keyof typeof PATHS;

interface IconProps extends Omit<SVGProps<SVGSVGElement>, 'name'> {
  name: IconName;
}

export function Icon({ name, className = '', ...rest }: IconProps) {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.65}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      {...rest}
    >
      <path d={PATHS[name]} />
    </svg>
  );
}

export function BrandMark() {
  return (
    <svg viewBox="0 0 28 28" className="brand-mark" aria-hidden="true">
      <circle cx="14" cy="14" r="12" fill="none" stroke="currentColor" strokeWidth="1.5" />
      <ellipse
        cx="14"
        cy="14"
        rx="6.8"
        ry="12"
        transform="rotate(36 14 14)"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
      />
      <ellipse
        cx="14"
        cy="14"
        rx="2.3"
        ry="12"
        transform="rotate(36 14 14)"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
      />
    </svg>
  );
}

const KEYWORD_ICONS: Array<[RegExp, IconName]> = [
  [/shell|terminal|cli|bash/, 'terminal'],
  [/code|api|refactor|dev/, 'code'],
  [/review|audit|security/, 'review'],
  [/literature|doc|read|paper|book|summar/, 'book'],
  [/write|latex|draft|changelog/, 'pen'],
  [/test|pytest|bench|experiment/, 'flask'],
  [/chart|viz|plot|figure/, 'chart'],
  [/sql|csv|data|table|clean/, 'data'],
  [/git|branch|worktree|workflow/, 'branch'],
  [/math|proof|stat|calc/, 'proof'],
  [/query|filter|search/, 'filter'],
];

const FALLBACK_ICONS: IconName[] = [
  'compass',
  'book',
  'flask',
  'pen',
  'review',
  'plot',
  'branch',
  'filter',
  'box',
  'data',
  'chart',
];

export function skillIcon(name: string): IconName {
  const lower = name.toLowerCase();
  for (const [re, icon] of KEYWORD_ICONS) {
    if (re.test(lower)) return icon;
  }
  let hash = 0;
  for (let i = 0; i < name.length; i += 1) hash = (hash * 31 + name.charCodeAt(i)) >>> 0;
  return FALLBACK_ICONS[hash % FALLBACK_ICONS.length];
}

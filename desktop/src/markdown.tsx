import type { ReactNode } from 'react';

/**
 * Small, safe Markdown renderer for editor preview and reading mode.
 * Builds React elements directly — no innerHTML, no XSS surface, no network.
 * Links render as styled non-navigating spans (showing target in title) so
 * clicking preview never navigates the Tauri WebView away from Organon.
 */

let keySeq = 0;
function nextKey(prefix: string): string {
  keySeq += 1;
  return `${prefix}-${keySeq}`;
}

function renderInline(text: string): ReactNode[] {
  const out: ReactNode[] = [];
  // Tokenize inline code, bold, links and italic without nested regex blowups.
  const re = /(`[^`]+`|\*\*[^*]+\*\*|\[[^\]]+\]\([^)\s]+\)|\*[^*]+\*)/g;
  let last = 0;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text)) !== null) {
    if (m.index > last) out.push(text.slice(last, m.index));
    const tok = m[0];
    if (tok.startsWith('`')) {
      out.push(
        <code key={nextKey('ic')} className="pv-code">
          {tok.slice(1, -1)}
        </code>,
      );
    } else if (tok.startsWith('**')) {
      out.push(<strong key={nextKey('b')}>{tok.slice(2, -2)}</strong>);
    } else if (tok.startsWith('[')) {
      const mm = /^\[([^\]]+)\]\(([^)]+)\)$/.exec(tok);
      if (mm) {
        out.push(
          <span key={nextKey('lk')} className="pv-link" title={mm[2]}>
            {mm[1]}
          </span>,
        );
      } else {
        out.push(tok);
      }
    } else if (tok.startsWith('*')) {
      out.push(<em key={nextKey('i')}>{tok.slice(1, -1)}</em>);
    }
    last = re.lastIndex;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}

export function MarkdownPreview({ text }: { text: string }) {
  const lines = text.replace(/\r\n/g, '\n').split('\n');
  const blocks: ReactNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i += 1;
      continue;
    }

    // Fenced code block
    const fence = /^ {0,3}(```+|~~~+)\s*(\S*)/.exec(line);
    if (fence) {
      const marker = fence[1];
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith(marker)) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      blocks.push(
        <pre key={nextKey('pre')} className="pv-pre">
          <code>{codeLines.join('\n')}</code>
        </pre>,
      );
      continue;
    }

    // Heading
    const h = /^(#{1,6})\s+(.+?)\s*#*$/.exec(line);
    if (h) {
      const level = h[1].length;
      const content = renderInline(h[2]);
      const k = nextKey('h');
      if (level === 1) blocks.push(<h1 key={k}>{content}</h1>);
      else if (level === 2) blocks.push(<h2 key={k}>{content}</h2>);
      else if (level === 3) blocks.push(<h3 key={k}>{content}</h3>);
      else blocks.push(<h4 key={k}>{content}</h4>);
      i += 1;
      continue;
    }

    // Horizontal rule
    if (/^ {0,3}([-*_])(?:\s*\1){2,}\s*$/.test(line)) {
      blocks.push(<hr key={nextKey('hr')} />);
      i += 1;
      continue;
    }

    // Blockquote
    if (/^ {0,3}>\s?/.test(line)) {
      const ql: string[] = [];
      while (i < lines.length && /^ {0,3}>\s?/.test(lines[i])) {
        ql.push(lines[i].replace(/^ {0,3}>\s?/, ''));
        i += 1;
      }
      blocks.push(
        <blockquote key={nextKey('q')} className="pv-quote">
          {ql.map((l, idx) => (
            <p key={idx}>{renderInline(l)}</p>
          ))}
        </blockquote>,
      );
      continue;
    }

    // Unordered list
    if (/^\s*[-*]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*[-*]\s+/, ''));
        i += 1;
      }
      blocks.push(
        <ul key={nextKey('ul')}>
          {items.map((it, idx) => (
            <li key={idx}>{renderInline(it)}</li>
          ))}
        </ul>,
      );
      continue;
    }

    // Ordered list
    if (/^\s*\d+[.)]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*\d+[.)]\s+/, ''));
        i += 1;
      }
      blocks.push(
        <ol key={nextKey('ol')}>
          {items.map((it, idx) => (
            <li key={idx}>{renderInline(it)}</li>
          ))}
        </ol>,
      );
      continue;
    }

    // Paragraph (collect consecutive plain lines)
    const pl: string[] = [line.trim()];
    i += 1;
    while (
      i < lines.length &&
      lines[i].trim() &&
      !/^(#{1,6}\s| {0,3}(```+|~~~+)|\s*[-*]\s+|\s*\d+[.)]\s+| {0,3}>\s?)/.test(lines[i])
    ) {
      pl.push(lines[i].trim());
      i += 1;
    }
    blocks.push(<p key={nextKey('p')}>{renderInline(pl.join(' '))}</p>);
  }

  return <div className="pv-root">{blocks}</div>;
}

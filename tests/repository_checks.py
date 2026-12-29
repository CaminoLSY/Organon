"""Offline checks for repository Markdown; standard library only.

Supports inline/reference links, ATX/setext headings and fenced code. This is a
checker for this repository's Markdown, not a complete CommonMark renderer.
External URLs are deliberately not fetched. JSON evaluation snapshots are data.
"""
import html
import re
import unicodedata
from pathlib import Path
from urllib.parse import unquote, urlsplit


def prose_lines(text):
    lines = text.splitlines()
    fence = None
    frontmatter = bool(lines and lines[0] == '---' and '---' in lines[1:])
    result = []
    for number, line in enumerate(lines):
        if frontmatter:
            if number and line == '---':
                frontmatter = False
            result.append('')
            continue
        marker = re.match(r'^ {0,3}(`{3,}|~{3,})', line)
        if marker:
            run = marker[1]
            if fence is None:
                fence = run
            elif run[0] == fence[0] and len(run) >= len(fence):
                fence = None
            result.append('')
            continue
        result.append('' if fence else line)
    return result


def heading_ids(text):
    used = set()
    lines = prose_lines(text)
    for i, line in enumerate(lines):
        atx = re.match(r'^ {0,3}#{1,6}\s+(.+?)\s*#*$', line)
        setext = i and lines[i - 1].strip() and re.fullmatch(r' {0,3}(?:=+|-+)\s*', line)
        if not atx and not setext:
            continue
        title = atx[1] if atx else lines[i - 1].strip()
        title = re.sub(r'\[([^\]]+)\]\([^)]*\)', r'\1', title)
        title = re.sub(r'<[^>]*>', '', title)
        title = re.sub(r'(?<!\w)_(.+?)_(?!\w)', r'\1', title)
        title = html.unescape(title).lower()
        base = ''.join(c for c in title if c.isalnum() or
                       unicodedata.category(c).startswith('M') or c in '-_ ')
        base = base.replace(' ', '-')
        anchor, suffix = base, 0
        while anchor in used:
            suffix += 1
            anchor = f'{base}-{suffix}'
        used.add(anchor)
    visible_html = '\n'.join(re.sub(r'(`+).*?\1', '', line) for line in lines)
    used.update(re.findall(r'<a\s+(?:id|name)=["\']([^"\']+)["\']', visible_html))
    return used


def destination(value):
    value = value.strip()
    if value.startswith('<'):
        return value[1:value.index('>')]
    return value.split()[0] if value else ''


def markdown_links(text):
    """Return (line number, target); handle balanced parentheses in destinations."""
    lines = [re.sub(r'(`+).*?\1', '', s) for s in prose_lines(text)]
    definitions = {}

    def normalize(s):
        return ' '.join(s.lower().split())
    for line in lines:
        match = re.match(r'^ {0,3}\[([^\]]+)\]:\s*(.+)', line)
        if match:
            definitions[normalize(match[1])] = destination(match[2])
    for number, line in enumerate(lines, 1):
        if re.match(r'^ {0,3}\[[^\]]+\]:', line):
            continue
        consumed = set()
        for match in re.finditer(r'!?\[[^\]\n]*\]\(', line):
            start, pos, depth = match.end(), match.end(), 1
            while pos < len(line) and depth:
                if line[pos] == '\\':
                    pos += 2
                    continue
                depth += (line[pos] == '(') - (line[pos] == ')')
                pos += 1
            if depth:
                raise ValueError(f'line {number}: unclosed link destination')
            consumed.update(range(match.start(), pos))
            yield number, destination(line[start:pos - 1])
        for match in re.finditer(r'!?\[([^\]\n]+)\](?:\[([^\]\n]*)\])?', line):
            if match.start() in consumed:
                continue
            key = normalize(match[2] or match[1])
            if key in definitions:
                yield number, definitions[key]
            elif match[2] is not None:
                raise ValueError(f'line {number}: undefined reference {key!r}')


def check_links(root, package=None):
    root = Path(root).resolve()
    package = Path(package).resolve() if package else None
    errors, count = [], 0
    documents = {p.resolve(): p.read_text(encoding='utf-8')
                 for p in root.rglob('*.md')
                 if not ({'.git', 'node_modules', 'target', 'dist', '.venv'} & set(p.parts))}
    anchors = {p: heading_ids(text) for p, text in documents.items()}
    for source, text in documents.items():
        try:
            links = list(markdown_links(text))
        except ValueError as error:
            errors.append(f'{source.relative_to(root)}: {error}')
            continue
        for line, target in links:
            location = f'{source.relative_to(root)}:{line}: {target}'
            if re.match(r'^[A-Za-z]:[\\/]', target) or '\\' in target:
                errors.append(location + ' is not portable')
                continue
            parsed = urlsplit(target)
            if parsed.scheme or parsed.netloc:
                continue
            count += 1
            path = unquote(parsed.path)
            resolved = (source.parent / path).resolve() if path else source
            boundary = package if package and source.is_relative_to(package) else root
            if path.startswith('/') or not resolved.is_relative_to(boundary):
                errors.append(location + ' escapes its install/repository boundary')
            elif not resolved.exists():
                errors.append(location + ' does not exist')
            elif parsed.fragment:
                if resolved.is_dir():
                    resolved = resolved / 'README.md'
                fragment = unquote(parsed.fragment)
                if fragment not in anchors.get(resolved, set()):
                    errors.append(location + ' has no matching anchor')
    return errors, count


def check_skill_name(package):
    package = Path(package)
    text = (package / 'SKILL.md').read_text(encoding='utf-8')
    header = re.match(r'\A---\r?\n(.*?)\r?\n---(?:\r?\n|\Z)', text, re.DOTALL)
    names = re.findall(r'''^name:[ \t]*(['"]?)([a-z0-9-]+)\1[ \t]*(?:#.*)?$''',
                       header[1], re.MULTILINE) if header else []
    return [name for _, name in names] == [package.name]

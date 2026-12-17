import tempfile
import unittest
from pathlib import Path
from urllib.parse import unquote, urlsplit

from repository_checks import check_links, check_skill_name, heading_ids, markdown_links

REPOSITORY = Path(__file__).resolve().parents[1]
EXAMPLES = REPOSITORY / 'examples'
SKILLS = sorted(p for p in EXAMPLES.iterdir() if p.is_dir()) if EXAMPLES.is_dir() else []


def reachable_markdown(package):
    """Markdown files reachable from SKILL.md via local links inside the package."""
    package = package.resolve()
    start = (package / 'SKILL.md').resolve()
    seen = {start}
    stack = [start]
    while stack:
        source = stack.pop()
        if source.suffix != '.md':
            continue
        for _, target in markdown_links(source.read_text(encoding='utf-8')):
            parsed = urlsplit(target)
            path = unquote(parsed.path)
            if parsed.scheme or parsed.netloc or not path:
                continue
            resolved = (source.parent / path).resolve()
            if resolved.is_relative_to(package) and resolved.is_file() and resolved not in seen:
                seen.add(resolved)
                stack.append(resolved)
    return seen


class RepositoryTests(unittest.TestCase):
    def test_all_local_links_and_anchors(self):
        errors, count = check_links(REPOSITORY)
        self.assertGreater(count, 0)
        self.assertEqual(errors, [], '\n'.join(errors))

    def test_skill_packages_are_self_contained(self):
        for package in SKILLS:
            with self.subTest(skill=package.name):
                errors, _ = check_links(REPOSITORY, package)
                self.assertEqual(errors, [], '\n'.join(errors))

    def test_skill_name_matches_install_folder(self):
        for package in SKILLS:
            with self.subTest(skill=package.name):
                self.assertTrue(check_skill_name(package))

    def test_main_card_reaches_every_reference(self):
        for package in SKILLS:
            with self.subTest(skill=package.name):
                reachable = reachable_markdown(package)
                references_dir = package / 'references'
                references = ({p.resolve() for p in references_dir.rglob('*.md')}
                              if references_dir.is_dir() else set())
                missing = sorted(str(p.relative_to(package)) for p in references - reachable)
                self.assertEqual(missing, [], f'References unreachable from main card: {missing}')


class CheckerRegressionTests(unittest.TestCase):
    def test_unicode_markup_and_heading_collisions(self):
        text = '# **Same**\n## Same\n## Same-1\n## 时间与历史\n## Poincaré: a limit?\n'
        self.assertEqual(heading_ids(text),
                         {'same', 'same-1', 'same-1-1', '时间与历史', 'poincaré-a-limit'})

    def test_code_examples_are_not_links_or_headings(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'README.md').write_text(
                '# Real\n```md\n# Fake\n[x](missing.md)\n```\n'
                '`[x](also-missing.md)`\n[real](#real)\n', encoding='utf-8')
            self.assertEqual(check_links(root), ([], 1))
            (root / 'anchor.md').write_text(
                '```html\n<a id="fake"></a>\n```\n'
                '`<a id="also-fake"></a>`\n[x](#fake)\n[y](#also-fake)\n', encoding='utf-8')
            self.assertEqual(len(check_links(root)[0]), 2)

    def test_broken_anchor_missing_file_and_undefined_reference_fail(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'README.md').write_text('# Present\n[x](#absent)\n[y](gone.md)\n', encoding='utf-8')
            errors, _ = check_links(root)
            self.assertEqual(len(errors), 2)
            (root / 'other.md').write_text('[x][undefined]\n', encoding='utf-8')
            self.assertEqual(len(check_links(root)[0]), 3)

    def test_relative_reference_encoded_and_directory_links(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'sub').mkdir()
            (root / 'sub/README.md').write_text('Child\n=====\n', encoding='utf-8')
            (root / 'a (b).md').write_text('# 中文\n', encoding='utf-8')
            (root / 'README.md').write_text(
                '[one][target]\n[target]: <a (b).md#%E4%B8%AD%E6%96%87>\n'
                '[two](a%20(b).md#中文)\n[three](sub/#child)\n', encoding='utf-8')
            self.assertEqual(check_links(root), ([], 3))

    def test_runtime_cannot_depend_on_eval_or_escape_repository(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            package = root / 'skill'
            package.mkdir()
            (root / 'eval.md').write_text('# Old\n', encoding='utf-8')
            (package / 'SKILL.md').write_text('[old](../eval.md)\n[out](../../outside.md)\n', encoding='utf-8')
            self.assertEqual(len(check_links(root, package)[0]), 2)

    def test_reference_reachability_allows_indirect_index_but_rejects_orphans(self):
        with tempfile.TemporaryDirectory() as directory:
            package = Path(directory).resolve() / 'skill'
            (package / 'references').mkdir(parents=True)
            (package / 'SKILL.md').write_text('[index](references/index.md)\n', encoding='utf-8')
            (package / 'references' / 'index.md').write_text('[detail](detail.md)\n', encoding='utf-8')
            detail = package / 'references' / 'detail.md'
            detail.write_text('# Detail\n', encoding='utf-8')
            self.assertIn(detail, reachable_markdown(package))
            orphan = package / 'references' / 'orphan.md'
            orphan.write_text('# Orphan\n', encoding='utf-8')
            self.assertNotIn(orphan, reachable_markdown(package))

    def test_name_mismatch_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            package = Path(directory) / 'right-name'
            package.mkdir()
            card = package / 'SKILL.md'
            card.write_text('---\nname: wrong-name\n---\n# Test\n', encoding='utf-8')
            self.assertFalse(check_skill_name(package))
            card.write_text('---\nname: right-name\n---\n# Test\n', encoding='utf-8')
            self.assertTrue(check_skill_name(package))
            card.write_text("---\nname: 'right-name' # installation name\n---\n", encoding='utf-8')
            self.assertTrue(check_skill_name(package))

    def test_leading_horizontal_rule_does_not_hide_links(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'README.md').write_text('---\n# Title\n[bad](gone.md)\n', encoding='utf-8')
            self.assertEqual(len(check_links(root)[0]), 1)


if __name__ == '__main__':
    unittest.main()

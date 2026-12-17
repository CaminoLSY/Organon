"""Contract checks shared by every skill under skills/."""
import re
import unittest
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]
SKILLS = REPOSITORY / 'skills'
SKILL_DIRS = sorted(p for p in SKILLS.iterdir() if p.is_dir())

LOCAL_PATH_PATTERNS = [
    re.compile(r'(?<![A-Za-z0-9])[A-Za-z]:[\\/]'),
    re.compile(r'(?<![A-Za-z0-9:/])(?:/Users/|/home/)[A-Za-z0-9._-]+/'),
    re.compile(r'\b(?:CHR|ALM|CRE|FUG)-\d{3}\b'),
    re.compile(r'\bPaper[ _]?0\d\b'),
]


def frontmatter(card: Path) -> dict[str, str]:
    text = card.read_text(encoding='utf-8')
    match = re.match(r'\A---\n(.*?)\n---\n', text, re.DOTALL)
    if not match:
        return {}
    data: dict[str, str] = {}
    for line in match.group(1).splitlines():
        if ':' in line and not line.startswith(' '):
            key, value = line.split(':', 1)
            data[key.strip()] = value.strip().strip('"').strip("'")
    return data


class SkillContractTests(unittest.TestCase):
    def test_at_least_two_skills_present(self):
        self.assertGreaterEqual(len(SKILL_DIRS), 2)

    def test_each_skill_has_card_license_and_matching_name(self):
        for skill in SKILL_DIRS:
            with self.subTest(skill=skill.name):
                card = skill / 'SKILL.md'
                self.assertTrue(card.is_file())
                self.assertTrue((skill / 'LICENSE').is_file())
                meta = frontmatter(card)
                self.assertEqual(meta.get('name'), skill.name)
                self.assertTrue(meta.get('description'))
                self.assertFalse((skill / 'evals').exists())

    def test_each_skill_has_minimal_install_layout(self):
        for skill in SKILL_DIRS:
            with self.subTest(skill=skill.name):
                entries = {p.name for p in skill.iterdir()}
                self.assertLessEqual(entries, {'SKILL.md', 'LICENSE', 'references', 'scripts'})
                for path in skill.rglob('*'):
                    if path.is_file() and '__pycache__' not in path.parts:
                        self.assertTrue(path.name == 'LICENSE' or path.suffix in {'.md', '.py'})

    def test_no_local_paths_or_internal_ids_in_public_text(self):
        text_suffixes = {'.md', '.py', '.json', '.txt', '.yaml', '.yml'}
        for path in SKILLS.rglob('*'):
            if not path.is_file() or path.suffix.lower() not in text_suffixes:
                continue
            text = path.read_text(encoding='utf-8', errors='ignore')
            for pattern in LOCAL_PATH_PATTERNS:
                self.assertIsNone(
                    pattern.search(text),
                    f'{path.relative_to(REPOSITORY)} matches {pattern.pattern!r}',
                )


if __name__ == '__main__':
    unittest.main()

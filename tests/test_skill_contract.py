"""Contract checks for example skill packages shipped as fixtures."""
import unittest
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]
EXAMPLES = REPOSITORY / 'examples'
SKILL_DIRS = sorted(p for p in EXAMPLES.iterdir() if p.is_dir())


class ExampleContractTests(unittest.TestCase):
    def test_examples_present_and_well_formed(self):
        self.assertGreaterEqual(len(SKILL_DIRS), 2)
        for skill in SKILL_DIRS:
            with self.subTest(skill=skill.name):
                card = skill / 'SKILL.md'
                self.assertTrue(card.is_file())
                self.assertTrue((skill / 'LICENSE').is_file())
                text = card.read_text(encoding='utf-8')
                self.assertTrue(text.startswith('---\n'))
                self.assertIn(f'name: {skill.name}\n', text)
                self.assertIn('description:', text)


if __name__ == '__main__':
    unittest.main()

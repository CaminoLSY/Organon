"""Repository layout checks for the tool repository."""
import unittest
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]


class RepositoryLayoutTests(unittest.TestCase):
    def test_tool_repo_has_no_research_skill_library(self):
        self.assertFalse((REPOSITORY / 'skills').exists())
        self.assertFalse((REPOSITORY / 'SKILL.md').exists())

    def test_rust_crate_and_docs_present(self):
        self.assertTrue((REPOSITORY / 'rust' / 'Cargo.toml').is_file())
        self.assertTrue((REPOSITORY / 'docs' / 'CLI.md').is_file())


if __name__ == '__main__':
    unittest.main()

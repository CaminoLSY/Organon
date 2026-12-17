"""Install-boundary checks for the skill packages; standard library only."""
import shutil
import tempfile
import unittest
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]
PACKAGE = REPOSITORY / 'skills' / 'research-brainstorm'


class InstallBoundaryTests(unittest.TestCase):
    def test_repository_root_is_not_a_skill(self):
        self.assertFalse((REPOSITORY / 'SKILL.md').exists())
        self.assertTrue((REPOSITORY / 'skills').is_dir())

    def test_package_contains_only_runtime_and_license(self):
        self.assertEqual({p.name for p in PACKAGE.iterdir()},
                         {'SKILL.md', 'references', 'LICENSE'})
        for item in PACKAGE.rglob('*'):
            self.assertTrue(item.resolve().is_relative_to(PACKAGE.resolve()))
            if item.is_file():
                self.assertTrue(item.name == 'LICENSE' or item.suffix == '.md')

    def test_license_travels_with_the_package(self):
        self.assertEqual((PACKAGE / 'LICENSE').read_bytes(),
                         (REPOSITORY / 'LICENSE').read_bytes())

    def test_copying_package_excludes_evaluation_snapshots(self):
        with tempfile.TemporaryDirectory(prefix='brainstorm-install-') as directory:
            temporary_root = Path(directory).resolve()
            installed = temporary_root / 'research-brainstorm'
            self.assertTrue(installed.resolve().is_relative_to(temporary_root))
            shutil.copytree(PACKAGE, installed)
            names = {p.relative_to(installed).as_posix() for p in installed.rglob('*') if p.is_file()}
            self.assertIn('SKILL.md', names)
            self.assertIn('LICENSE', names)
            self.assertTrue(any(n.startswith('references/') for n in names))
            self.assertFalse(any('evals' in n or n.endswith('.json') for n in names))
            self.assertEqual((installed / 'SKILL.md').read_bytes(), (PACKAGE / 'SKILL.md').read_bytes())


if __name__ == '__main__':
    unittest.main()

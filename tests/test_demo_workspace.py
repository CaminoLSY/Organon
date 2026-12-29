"""Tests for scripts/make_demo_workspace.py (link-safe fixtures, stdlib only)."""
import hashlib
import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]
SCRIPT = REPOSITORY / "scripts" / "make_demo_workspace.py"


def load_module():
    spec = importlib.util.spec_from_file_location("make_demo_workspace", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


MOD = load_module()


def tree_hash(root: Path) -> str:
    h = hashlib.sha256()
    for p in sorted(root.rglob("*")):
        if p.is_file():
            h.update(str(p.relative_to(root)).replace("\\", "/").encode("utf-8"))
            h.update(p.read_bytes())
    return h.hexdigest()


class DemoWorkspaceTests(unittest.TestCase):
    def test_builds_expected_layout_and_preserves_sources(self):
        with tempfile.TemporaryDirectory() as td:
            out = Path(td) / "demo"
            r = subprocess.run(
                [sys.executable, str(SCRIPT), "--out", str(out)],
                capture_output=True,
                text=True,
                check=True,
            )
            info = json.loads(r.stdout)
            self.assertEqual(info["library_count"], 14)
            self.assertEqual(info["target_count"], 7)

            before = tree_hash(out / "library")
            targets = json.loads((out / ".organon" / "targets.json").read_text(encoding="utf-8"))["targets"]
            self.assertEqual(len(targets), 7)
            self.assertEqual([t["id"] for t in targets if t["cloud"]], ["claude-web", "chatgpt"])

            # Claude skills dir shares canonical target with .agents when link succeeded.
            claude_dir = Path(targets[0]["skills_dir"])
            agents_dir = Path(targets[1]["skills_dir"])
            if MOD.is_link_entry(claude_dir):
                self.assertEqual(claude_dir.resolve(), agents_dir.resolve())

            # Remove a codex link entry via the link-safe helper; library must remain byte-identical.
            codex_code = Path(targets[2]["skills_dir"]) / "code-review"
            if MOD.is_link_entry(codex_code):
                MOD.unlink_entry_only(codex_code)
                self.assertFalse(MOD.lexists(codex_code))
            self.assertEqual(tree_hash(out / "library"), before)

            # Rebuild via --force removes links without deleting library sources mid-delete,
            # and still leaves a complete fresh workspace afterwards.
            r2 = subprocess.run(
                [sys.executable, str(SCRIPT), "--out", str(out), "--force"],
                capture_output=True,
                text=True,
                check=True,
            )
            info2 = json.loads(r2.stdout)
            self.assertEqual(info2["library_count"], 14)
            self.assertEqual(tree_hash(out / "library"), before)


if __name__ == "__main__":
    unittest.main()

"""End-to-end CLI tests for `organon hub` (matrix, plan, apply, undo, history).

The tests build everything inside fresh temporary directories and never touch
the real user home directory. They skip cleanly when no built `organon` binary
is available (set ORGANON_BIN or build with cargo).
"""
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

import pytest

REPOSITORY = Path(__file__).resolve().parents[1]


def find_binary():
    suffix = "organon.exe" if os.name == "nt" else "organon"
    candidates = []
    env = os.environ.get("ORGANON_BIN")
    if env:
        candidates.append(Path(env))
        if os.name == "nt" and not env.lower().endswith(".exe"):
            candidates.append(Path(env + ".exe"))
    target_dir = os.environ.get("CARGO_TARGET_DIR")
    if target_dir:
        candidates.extend([Path(target_dir) / "debug" / suffix, Path(target_dir) / "release" / suffix])
    rust_target = REPOSITORY / "rust" / "target"
    candidates.extend([rust_target / "release" / suffix, rust_target / "debug" / suffix])
    which = shutil.which("organon")
    if which:
        candidates.append(Path(which))
    for candidate in candidates:
        if candidate.is_file():
            return candidate.resolve()
    return None


BINARY = find_binary()
if BINARY is None:
    pytest.skip(
        "organon binary not built; set ORGANON_BIN or build with cargo",
        allow_module_level=True,
    )

SKILL_TEMPLATE = """---
name: {name}
description: "{description}"
---

# {name}

{body}
"""


def run_cli(*args, expect_ok=True):
    env = dict(os.environ)
    env["PYTHONUTF8"] = "1"
    proc = subprocess.run(
        [str(BINARY), *args],
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if expect_ok and proc.returncode != 0:
        raise AssertionError(
            f"command failed ({proc.returncode}): {' '.join(args)}\n"
            f"stdout: {proc.stdout}\nstderr: {proc.stderr}"
        )
    return proc


def run_json(*args):
    proc = run_cli(*args)
    return json.loads(proc.stdout)


def write_skill(root, name, description="Helper skill for hub CLI tests.", body="Follow the instructions."):
    skill_dir = Path(root) / name
    skill_dir.mkdir(parents=True, exist_ok=True)
    (skill_dir / "SKILL.md").write_text(
        SKILL_TEMPLATE.format(name=name, description=description, body=body),
        encoding="utf-8",
    )
    (skill_dir / "LICENSE").write_text("MIT License\n", encoding="utf-8")
    return skill_dir


def make_dir_link(target, link):
    """Create a directory junction (Windows) or symlink (POSIX); returns kind or None."""
    target = Path(target)
    link = Path(link)
    link.parent.mkdir(parents=True, exist_ok=True)
    if os.name == "nt":
        proc = subprocess.run(
            ["cmd", "/c", "mklink", "/J", str(link), str(target)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        )
        return "junction" if proc.returncode == 0 and link.exists() else None
    try:
        link.symlink_to(target, target_is_directory=True)
    except OSError:
        return None
    return "symlink" if link.exists() else None


def make_env(tmp):
    base = Path(tmp)
    library = base / "library"
    workspace = base / "workspace"
    home = base / "home"
    library.mkdir()
    workspace.mkdir()
    home.mkdir()
    return base, library, workspace, home


def context_args(library, workspace, home, target_dirs=()):
    args = [
        "--library",
        str(library),
        "--workspace",
        str(workspace),
        "--home",
        str(home),
    ]
    for target_dir in target_dirs:
        args.extend(["--target-dirs", str(target_dir)])
    return args


def test_hub_matrix_cli_reports_library_targets_and_statuses():
    with tempfile.TemporaryDirectory() as tmp:
        _base, library, workspace, home = make_env(tmp)
        alpha = write_skill(library, "sample-alpha", "Alpha fixture for matrix CLI tests.")
        write_skill(library, "sample-beta", "Beta fixture for matrix CLI tests.")
        copy_target = workspace / "t1"
        copy_target.mkdir()
        shutil.copytree(alpha, copy_target / "sample-alpha")
        empty_target = workspace / "t2"
        empty_target.mkdir()
        local_target = workspace / "t3"
        write_skill(local_target, "local-only", "A target-only skill not present in the library.")
        matrix = run_json(
            "hub",
            "matrix",
            *context_args(library, workspace, home, [copy_target, empty_target, local_target]),
        )
        assert matrix["summary"]["library_count"] == 2
        assert matrix["summary"]["target_count"] == 3
        rows = {row["name"]: row for row in matrix["matrix_rows"]}
        assert set(rows) == {"local-only", "sample-alpha", "sample-beta"}
        assert rows["sample-alpha"]["in_library"] is True
        assert rows["sample-alpha"]["per_target"]["t1"]["status"] == "synced"
        assert rows["sample-alpha"]["per_target"]["t1"]["glyph"] == "●"
        assert rows["sample-alpha"]["per_target"]["t2"]["status"] == "missing"
        assert rows["sample-alpha"]["per_target"]["t2"]["glyph"] == "○"
        assert rows["local-only"]["in_library"] is False
        assert rows["local-only"]["per_target"]["t3"]["status"] == "not_in_library"
        assert rows["local-only"]["per_target"]["t3"]["glyph"] == "•"
        library_entry = next(item for item in matrix["library"] if item["name"] == "sample-alpha")
        skill_bytes = (alpha / "SKILL.md").stat().st_size
        assert library_entry["est_tokens"] == (skill_bytes + 3) // 4
        assert library_entry["audit"]["status"] == "ok"
        assert matrix["shared_directories"] == []


def test_hub_plan_apply_matrix_sync_and_stale_plan():
    with tempfile.TemporaryDirectory() as tmp:
        _base, library, workspace, home = make_env(tmp)
        write_skill(library, "sample-alpha", "Alpha fixture for plan tests.")
        target_dir = workspace / "t1"
        target_dir.mkdir()
        selector = context_args(library, workspace, home, [target_dir])
        plan = run_json(
            "hub", "plan", "--target", "t1", "--skills", "sample-alpha", "--link-mode", "copy", *selector
        )
        assert len(plan["plan_id"]) == 64
        assert plan["summary"] == {"add": 1, "update": 0, "unchanged": 0, "remove": 0}
        assert plan["actions"][0]["op"] == "add"
        assert plan["actions"][0]["target_id"] == "t1"
        assert plan["actions"][0]["diff"][0]["kind"] == "+"
        assert plan["selection"]["changes"][0]["target_id"] == "t1"
        assert not (target_dir / "sample-alpha").exists()

        applied = run_json(
            "hub",
            "apply",
            "--target",
            "t1",
            "--skills",
            "sample-alpha",
            "--link-mode",
            "copy",
            "--expected-plan-id",
            plan["plan_id"],
            "--allow-dir",
            str(workspace),
            *selector,
        )
        assert applied["txn_id"].startswith("txn_")
        assert applied["applied"]["add"] == 1
        assert len(applied["receipt_sha256"]) == 64
        row = next(r for r in applied["matrix"]["matrix_rows"] if r["name"] == "sample-alpha")
        assert row["per_target"]["t1"]["status"] == "synced"
        installed = target_dir / "sample-alpha" / "SKILL.md"
        assert installed.read_text(encoding="utf-8") == (library / "sample-alpha" / "SKILL.md").read_text(
            encoding="utf-8"
        )
        managed = json.loads((target_dir / ".organon-managed.json").read_text(encoding="utf-8"))
        assert managed["skills"] == ["sample-alpha"]

        # External modification after preview invalidates the old plan id.
        installed.write_text(installed.read_text(encoding="utf-8") + "\nexternal edit\n", encoding="utf-8")
        stale = run_cli(
            "hub",
            "apply",
            "--target",
            "t1",
            "--skills",
            "sample-alpha",
            "--link-mode",
            "copy",
            "--expected-plan-id",
            plan["plan_id"],
            "--allow-dir",
            str(workspace),
            *selector,
            expect_ok=False,
        )
        assert stale.returncode != 0
        assert "stale_plan" in (stale.stdout + stale.stderr)

        matrix = run_json("hub", "matrix", *context_args(library, workspace, home, [target_dir]))
        row = next(r for r in matrix["matrix_rows"] if r["name"] == "sample-alpha")
        assert row["per_target"]["t1"]["status"] == "drifted"
        assert row["per_target"]["t1"]["glyph"] == "◐"
        assert matrix["summary"]["updates_pending"] == 1

        fresh = run_json(
            "hub", "plan", "--target", "t1", "--skills", "sample-alpha", "--link-mode", "copy", *selector
        )
        assert fresh["summary"]["update"] == 1
        re_applied = run_json(
            "hub",
            "apply",
            "--target",
            "t1",
            "--skills",
            "sample-alpha",
            "--link-mode",
            "copy",
            "--expected-plan-id",
            fresh["plan_id"],
            "--allow-dir",
            str(workspace),
            *selector,
        )
        assert re_applied["applied"]["update"] == 1
        row = next(r for r in re_applied["matrix"]["matrix_rows"] if r["name"] == "sample-alpha")
        assert row["per_target"]["t1"]["status"] == "synced"


def test_hub_undo_restores_previous_state_and_preserves_link_sources():
    with tempfile.TemporaryDirectory() as tmp:
        _base, library, workspace, home = make_env(tmp)
        alpha = write_skill(library, "sample-alpha", "Alpha shared source for undo tests.")
        (alpha / "references").mkdir()
        (alpha / "references" / "proof.txt").write_text("proof-content\n", encoding="utf-8")
        t1 = workspace / "t1"
        t2 = workspace / "t2"
        t1.mkdir()
        t2.mkdir()
        if make_dir_link(alpha, t1 / "sample-alpha") is None:
            pytest.skip("directory links are not available on this platform")
        if make_dir_link(alpha, t2 / "sample-alpha") is None:
            pytest.skip("directory links are not available on this platform")
        selector = context_args(library, workspace, home, [t1, t2])
        plan = run_json("hub", "plan", "--target", "t1", "--remove-skills", "sample-alpha", *selector)
        assert plan["summary"]["remove"] == 1
        assert plan["actions"][0]["op"] == "remove"
        applied = run_json(
            "hub",
            "apply",
            "--target",
            "t1",
            "--remove-skills",
            "sample-alpha",
            "--expected-plan-id",
            plan["plan_id"],
            "--allow-dir",
            str(workspace),
            *selector,
        )
        assert applied["applied"]["remove"] == 1
        assert not (t1 / "sample-alpha").exists()
        assert not (t1 / "sample-alpha").is_symlink()
        assert (alpha / "SKILL.md").is_file()
        assert (alpha / "references" / "proof.txt").read_text(encoding="utf-8") == "proof-content\n"
        assert (t2 / "sample-alpha" / "SKILL.md").is_file()
        row = next(r for r in applied["matrix"]["matrix_rows"] if r["name"] == "sample-alpha")
        assert row["per_target"]["t1"]["status"] == "missing"
        assert row["per_target"]["t2"]["status"] == "linked_shared"

        undone = run_json("hub", "undo", "--txn", applied["txn_id"], "--allow-dir", str(workspace), *selector)
        assert undone["undone"] is True
        assert undone["restored"] == 1
        assert undone["skipped_external_changes"] == []
        assert (t1 / "sample-alpha" / "SKILL.md").is_file()
        assert (alpha / "references" / "proof.txt").read_text(encoding="utf-8") == "proof-content\n"
        assert (t2 / "sample-alpha" / "SKILL.md").is_file()
        history = run_json("hub", "history", "--allow-dir", str(workspace), *selector)
        txn = history["transactions"][0]
        assert txn["txn_id"] == applied["txn_id"]
        assert txn["status"] == "undone"
        assert txn["can_undo"] is False


def test_hub_undo_skips_externally_modified_files():
    with tempfile.TemporaryDirectory() as tmp:
        _base, library, workspace, home = make_env(tmp)
        write_skill(library, "sample-alpha", "Alpha fixture for undo skip tests.")
        target_dir = workspace / "t1"
        target_dir.mkdir()
        selector = context_args(library, workspace, home, [target_dir])
        plan = run_json("hub", "plan", "--target", "t1", "--skills", "sample-alpha", *selector)
        applied = run_json(
            "hub",
            "apply",
            "--target",
            "t1",
            "--skills",
            "sample-alpha",
            "--expected-plan-id",
            plan["plan_id"],
            "--allow-dir",
            str(workspace),
            *selector,
        )
        target_md = target_dir / "sample-alpha" / "SKILL.md"
        target_md.write_text("external edit\n", encoding="utf-8")
        undone = run_json("hub", "undo", "--txn", applied["txn_id"], "--allow-dir", str(workspace), *selector)
        assert undone["undone"] is False
        assert undone["restored"] == 0
        assert len(undone["skipped_external_changes"]) == 1
        assert "sample-alpha" in undone["skipped_external_changes"][0]
        assert target_md.read_text(encoding="utf-8") == "external edit\n"
        history = run_json("hub", "history", "--allow-dir", str(workspace), *selector)
        assert history["transactions"][0]["status"] == "partially_modified"
        assert history["transactions"][0]["can_undo"] is False


def test_hub_prune_managed_and_explicit_remove_skills():
    with tempfile.TemporaryDirectory() as tmp:
        _base, library, workspace, home = make_env(tmp)
        alpha = write_skill(library, "sample-alpha", "Alpha fixture for prune tests.")
        target_dir = workspace / "t1"
        target_dir.mkdir()
        shutil.copytree(alpha, target_dir / "sample-alpha")
        write_skill(target_dir, "user-tool", "A user skill that Organon does not manage.")
        write_skill(target_dir, "legacy-tool", "A managed skill no longer in the library.")
        (target_dir / ".organon-managed.json").write_text(
            json.dumps({"schema": "organon.managed.v1", "skills": ["sample-alpha", "legacy-tool"]}),
            encoding="utf-8",
        )
        selector = context_args(library, workspace, home, [target_dir])
        plan = run_json(
            "hub", "plan", "--target", "t1", "--skills", "sample-alpha", "--prune-managed", *selector
        )
        assert plan["summary"] == {"add": 0, "update": 0, "unchanged": 1, "remove": 1}
        remove_action = next(action for action in plan["actions"] if action["op"] == "remove")
        assert remove_action["skill"] == "legacy-tool"
        assert "prune_managed" in remove_action["reason"]
        applied = run_json(
            "hub",
            "apply",
            "--target",
            "t1",
            "--skills",
            "sample-alpha",
            "--prune-managed",
            "--expected-plan-id",
            plan["plan_id"],
            "--allow-dir",
            str(workspace),
            *selector,
        )
        assert applied["applied"]["remove"] == 1
        assert not (target_dir / "legacy-tool").exists()
        assert (target_dir / "sample-alpha" / "SKILL.md").is_file()
        assert (target_dir / "user-tool" / "SKILL.md").is_file()

        plan2 = run_json("hub", "plan", "--target", "t1", "--remove-skills", "user-tool", *selector)
        # Pure incremental toggle: only named skills appear in actions (no unrelated unchanged rows).
        assert plan2["summary"] == {"add": 0, "update": 0, "unchanged": 0, "remove": 1}
        applied2 = run_json(
            "hub",
            "apply",
            "--target",
            "t1",
            "--remove-skills",
            "user-tool",
            "--expected-plan-id",
            plan2["plan_id"],
            "--allow-dir",
            str(workspace),
            *selector,
        )
        assert applied2["applied"]["remove"] == 1
        assert not (target_dir / "user-tool").exists()
        assert (target_dir / "sample-alpha" / "SKILL.md").is_file()


def test_hub_plan_with_collection_names():
    with tempfile.TemporaryDirectory() as tmp:
        _base, library, workspace, home = make_env(tmp)
        write_skill(library, "sample-alpha", "Alpha fixture for collection tests.")
        write_skill(library, "sample-beta", "Beta fixture for collection tests.")
        write_skill(library, "sample-gamma", "Gamma fixture for collection tests.")
        target_dir = workspace / "t1"
        target_dir.mkdir()
        selector = context_args(library, workspace, home, [target_dir])
        full = run_json("hub", "plan", "--target", "t1", "--collection", "Full Library", *selector)
        assert full["summary"]["add"] == 3
        assert full["selection"]["changes"][0]["skills"] == ["sample-alpha", "sample-beta", "sample-gamma"]
        minimal = run_json("hub", "plan", "--target", "t1", "--collection", "Minimal", *selector)
        assert minimal["summary"]["add"] == 2
        assert minimal["selection"]["changes"][0]["skills"] == ["sample-alpha", "sample-beta"]
        missing = run_cli(
            "hub", "plan", "--target", "t1", "--collection", "Missing", *selector, expect_ok=False
        )
        assert missing.returncode != 0
        assert "not_found" in missing.stderr


def test_hub_link_mode_and_transaction_history():
    with tempfile.TemporaryDirectory() as tmp:
        _base, library, workspace, home = make_env(tmp)
        write_skill(library, "sample-alpha", "Alpha fixture for link mode tests.")
        target_dir = workspace / "t1"
        target_dir.mkdir()
        selector = context_args(library, workspace, home, [target_dir])
        plan = run_json(
            "hub", "plan", "--target", "t1", "--skills", "sample-alpha", "--link-mode", "link", *selector
        )
        assert plan["actions"][0]["entry_kind_after"] == "symlink"
        applied = run_json(
            "hub",
            "apply",
            "--target",
            "t1",
            "--skills",
            "sample-alpha",
            "--link-mode",
            "link",
            "--expected-plan-id",
            plan["plan_id"],
            "--allow-dir",
            str(workspace),
            *selector,
        )
        assert applied["applied"]["add"] == 1
        warnings = applied["applied"]["warnings"]
        assert isinstance(warnings, list)
        installed = target_dir / "sample-alpha" / "SKILL.md"
        assert installed.read_text(encoding="utf-8") == (library / "sample-alpha" / "SKILL.md").read_text(
            encoding="utf-8"
        )
        row = next(r for r in applied["matrix"]["matrix_rows"] if r["name"] == "sample-alpha")
        assert row["per_target"]["t1"]["status"] in {"linked_shared", "synced"}
        if warnings:
            assert any("Symlink privilege unavailable; installed as copy" in item for item in warnings)
        history = run_json("hub", "history", "--allow-dir", str(workspace), *selector)
        assert len(history["transactions"]) == 1
        txn = history["transactions"][0]
        assert txn["txn_id"] == applied["txn_id"]
        assert txn["target_id"] == "t1"
        assert txn["status"] == "applied"
        assert txn["can_undo"] is True
        assert txn["add"] == 1


def test_hub_matrix_shared_directory_reports_group():
    with tempfile.TemporaryDirectory() as tmp:
        _base, library, workspace, home = make_env(tmp)
        write_skill(library, "sample-alpha", "Alpha fixture for shared directory tests.")
        shared_dir = home / ".agents" / "skills"
        shared_dir.mkdir(parents=True)
        shutil.copytree(library / "sample-alpha", shared_dir / "sample-alpha")
        if make_dir_link(shared_dir, home / ".claude" / "skills") is None:
            pytest.skip("directory links are not available on this platform")
        matrix = run_json("hub", "matrix", "--library", str(library), "--workspace", str(workspace), "--home", str(home))
        ids = [target["id"] for target in matrix["targets"]]
        assert ids == ["claude", "agents"]
        shared = matrix["shared_directories"]
        assert len(shared) == 1
        assert sorted(shared[0]["targets"]) == ["agents", "claude"]
        assert "affects the other" in shared[0]["note"]
        assert matrix["targets"][0]["shared_directories_with"] == ["agents"]
        assert matrix["targets"][1]["shared_directories_with"] == ["claude"]
        row = next(r for r in matrix["matrix_rows"] if r["name"] == "sample-alpha")
        assert row["per_target"]["claude"]["status"] == "linked_shared"
        assert row["per_target"]["claude"]["glyph"] == "⛓"
        assert row["per_target"]["agents"]["status"] == "linked_shared"


def test_hub_discover_cli_lists_only_existing_dirs():
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp)
        (home / ".claude" / "skills").mkdir(parents=True)
        (home / ".agents" / "skills").mkdir(parents=True)
        (home / ".cursor" / "skills").mkdir(parents=True)
        (home / ".claude" / "CLAUDE.md").write_text("instructions\n", encoding="utf-8")
        result = run_json("hub", "discover", "--home", str(home))
        ids = [target["id"] for target in result["targets"]]
        assert ids == ["claude", "agents", "cursor"]
        claude = result["targets"][0]
        assert claude["label"] == "Claude Code"
        assert claude["kind"] == "claude"
        assert claude["cloud"] is False
        assert claude["instructions_file"].endswith("CLAUDE.md")
        for target in result["targets"]:
            assert {"id", "label", "kind", "skills_dir", "cloud"} <= set(target)


def test_hub_apply_sandbox_blocks_target_outside_allowed_roots():
    with tempfile.TemporaryDirectory() as allowed_tmp, tempfile.TemporaryDirectory() as outside_tmp:
        allowed = Path(allowed_tmp)
        library = allowed / "library"
        workspace = allowed / "workspace"
        home = allowed / "home"
        library.mkdir()
        workspace.mkdir()
        home.mkdir()
        write_skill(library, "sample-alpha", "Alpha fixture for sandbox tests.")
        outside_target = Path(outside_tmp) / "outside-target"
        outside_target.mkdir()
        selector = context_args(library, workspace, home, [outside_target])
        plan = run_json("hub", "plan", "--target", "outside-target", "--skills", "sample-alpha", *selector)
        assert plan["summary"]["add"] == 1
        blocked = run_cli(
            "hub",
            "apply",
            "--target",
            "outside-target",
            "--skills",
            "sample-alpha",
            "--expected-plan-id",
            plan["plan_id"],
            *selector,
            expect_ok=False,
        )
        assert blocked.returncode != 0
        assert "sandbox_violation" in (blocked.stdout + blocked.stderr)
        assert not (outside_target / "sample-alpha").exists()
        applied = run_json(
            "hub",
            "apply",
            "--target",
            "outside-target",
            "--skills",
            "sample-alpha",
            "--expected-plan-id",
            plan["plan_id"],
            "--allow-dir",
            str(outside_tmp),
            *selector,
        )
        assert applied["applied"]["add"] == 1
        assert (outside_target / "sample-alpha" / "SKILL.md").is_file()


def test_hub_matrix_out_and_force_flags_write_atomically():
    with tempfile.TemporaryDirectory() as tmp:
        base, library, workspace, home = make_env(tmp)
        write_skill(library, "sample-alpha", "Alpha fixture for --out tests.")
        out_path = base / "matrix.json"
        selector = context_args(library, workspace, home, [workspace / "t1"])
        first = run_cli("hub", "matrix", *selector, "--out", str(out_path))
        assert first.stdout.strip() == ""
        written = json.loads(out_path.read_text(encoding="utf-8"))
        assert written["summary"]["library_count"] == 1
        second = run_cli("hub", "matrix", *selector, "--out", str(out_path), expect_ok=False)
        assert second.returncode != 0
        assert "output_exists" in second.stderr
        assert json.loads(out_path.read_text(encoding="utf-8"))["summary"]["library_count"] == 1
        forced = run_cli("hub", "matrix", *selector, "--out", str(out_path), "--force")
        assert forced.returncode == 0
        assert json.loads(out_path.read_text(encoding="utf-8"))["summary"]["library_count"] == 1
        plan_out = base / "plan.json"
        run_cli(
            "hub",
            "plan",
            "--target",
            "t1",
            "--skills",
            "sample-alpha",
            *selector,
            "--out",
            str(plan_out),
        )
        plan_written = json.loads(plan_out.read_text(encoding="utf-8"))
        assert plan_written["summary"]["add"] == 1

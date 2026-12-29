"""End-to-end HTTP and CLI tests for Skill Studio APIs and pure-toggle hub behavior.

Starts `organon ui` on an OS-assigned loopback port with a fixed session token and
uses synthetic temporary directories only (never touches real user directories).
"""
import http.client
import json
import os
import queue
import shutil
import subprocess
import tempfile
import threading
from pathlib import Path

import pytest

REPOSITORY = Path(__file__).resolve().parents[1]
TOKEN = "0123456789abcdef" * 4
LICENSE_TEXT = (
    "MIT License\n\n"
    "Permission is hereby granted, free of charge, to any person obtaining a copy\n"
    "of this software and associated documentation files (the \"Software\"), to deal\n"
    "in the Software without restriction.\n"
)


def find_binary():
    env = os.environ.get("ORGANON_BIN")
    candidates = []
    if env:
        candidates.append(Path(env))
        if os.name == "nt" and not env.lower().endswith(".exe"):
            candidates.append(Path(env + ".exe"))
    release = REPOSITORY / "rust" / "target" / "release"
    candidates.append(release / ("organon.exe" if os.name == "nt" else "organon"))
    for candidate in candidates:
        if candidate.is_file():
            return candidate.resolve()
    return None


BINARY = find_binary()
if BINARY is None:
    pytest.skip(
        "organon binary not built; set ORGANON_BIN or build rust/Cargo.toml",
        allow_module_level=True,
    )


def write(path, content):
    path.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(content, bytes):
        path.write_bytes(content)
    else:
        path.write_text(content, encoding="utf-8")


def skill_md(name, description, body, extra=""):
    extra_block = (extra + "\n") if extra else ""
    return f'---\nname: {name}\ndescription: "{description}"\n{extra_block}---\n\n{body}\n'


def write_clean_skill(root, name, description, body="# Body\n\nInstructions here.", extra=""):
    folder = Path(root) / name
    write(folder / "SKILL.md", skill_md(name, description, body, extra))
    write(folder / "LICENSE", LICENSE_TEXT)
    return folder


def make_dir_link(target, link):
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
        return "junction" if proc.returncode == 0 else None
    try:
        link.symlink_to(target, target_is_directory=True)
    except OSError:
        return None
    return "symlink"


def build_workspace(library):
    write_clean_skill(
        library,
        "alpha",
        "Alpha skill for Skill Studio tests",
        "Follow [guide](references/guide.md) carefully.\n",
        "license: MIT\nmetadata: studio-fixture",
    )
    write(library / "alpha" / "references" / "guide.md", "# Guide\n\nOriginal guide text.\n")
    write(library / "alpha" / "references" / "old.md", "obsolete note\n")
    write_clean_skill(library, "beta", "Beta neighbor skill description", "Beta body text.")
    write_clean_skill(library, "gamma", "触发词描述测试", "Gamma body text.")


@pytest.fixture()
def ui_env():
    with tempfile.TemporaryDirectory(prefix="organon-edit-") as directory:
        root = Path(directory)
        workspace = root / "workspace"
        library = workspace / "examples"
        workspace.mkdir(parents=True, exist_ok=True)
        write(workspace / "LICENSE", LICENSE_TEXT)
        build_workspace(library)
        proc = subprocess.Popen(
            [
                str(BINARY),
                "ui",
                "--port",
                "0",
                "--no-open",
                "--token",
                TOKEN,
                "--library",
                str(library),
                "--workspace",
                str(workspace),
            ],
            cwd=str(workspace),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        lines = []
        ready = queue.Queue()

        def read_stderr():
            for line in proc.stderr:
                lines.append(line)
                if line.startswith("ORGANON_UI_URL="):
                    ready.put(line.strip())

        reader = threading.Thread(target=read_stderr, daemon=True)
        reader.start()
        try:
            try:
                url_line = ready.get(timeout=20)
            except queue.Empty:
                raise AssertionError("ui server did not announce URL; stderr=" + "".join(lines))
            assert url_line.startswith("ORGANON_UI_URL=http://127.0.0.1:")
            url = url_line.split("=", 1)[1]
            authority = url.split("://", 1)[1].split("/", 1)[0]
            port = int(authority.rsplit(":", 1)[1])
            yield {
                "root": root,
                "workspace": workspace,
                "library": library,
                "port": port,
                "proc": proc,
            }
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=10)
            reader.join(timeout=5)


def call(port, method, route, body=None, token=TOKEN):
    headers = {"Content-Type": "application/json"}
    if token is not None:
        headers["X-Organon-Token"] = token
    data = json.dumps(body).encode("utf-8") if body is not None else None
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
    try:
        connection.request(method, route, body=data, headers=headers)
        response = connection.getresponse()
        raw = response.read()
        status = response.status
    finally:
        connection.close()
    parsed = json.loads(raw.decode("utf-8")) if raw else {}
    return status, parsed


def run_cli(*args, cwd=None):
    env = dict(os.environ)
    env["PYTHONUTF8"] = "1"
    proc = subprocess.run(
        [str(BINARY), *args],
        cwd=str(cwd) if cwd else None,
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    assert proc.returncode == 0, f"CLI failed: {args}\n{proc.stdout}\n{proc.stderr}"
    return json.loads(proc.stdout)


def register_target(port, workspace, target_id="t1"):
    skills_dir = Path(workspace) / f"{target_id}-skills"
    skills_dir.mkdir(parents=True, exist_ok=True)
    status, payload = call(
        port,
        "POST",
        "/api/targets",
        body={
            "id": target_id,
            "label": target_id,
            "kind": "custom",
            "skills_dir": str(skills_dir),
            "cloud": False,
        },
    )
    assert status == 200, payload
    return skills_dir


def assert_summary_equals_actions(plan):
    actions = plan["actions"]
    summary = plan["summary"]
    for op in ("add", "update", "unchanged", "remove"):
        assert summary[op] == sum(1 for a in actions if a["op"] == op)


def test_skill_read_save_stale_undo_and_history_restore_over_http(ui_env):
    port = ui_env["port"]
    library = ui_env["library"]
    workspace = ui_env["workspace"]
    skill_dir = library / "alpha"
    skill_md_path = skill_dir / "SKILL.md"
    original_bytes = skill_md_path.read_bytes()
    write(skill_dir / "assets" / "logo.png", b"\x00\x89PNG\xff\x00")

    status, pkg = call(port, "POST", "/api/skills/read", body={"name": "alpha"})
    assert status == 200, pkg
    assert pkg["name"] == "alpha"
    assert pkg["dir_name"] == "alpha"
    assert pkg["description"] == "Alpha skill for Skill Studio tests"
    assert pkg["body"].startswith("Follow [guide](references/guide.md) carefully.")
    assert "license: MIT" in pkg["extra_frontmatter"]
    assert "metadata: studio-fixture" in pkg["extra_frontmatter"]
    assert "---" not in pkg["frontmatter_raw"]
    assert len(pkg["snapshot"]) == 64
    assert pkg["est_desc_tokens"] == (len(pkg["description"].encode("utf-8")) + 3) // 4
    assert pkg["est_tokens"] > pkg["est_desc_tokens"]
    assert pkg["audit"]["status"] == "ok"
    assert isinstance(pkg["description_note"], str) and pkg["description_note"]
    assert pkg["backups"] == []

    files_by_path = {item["path"]: item for item in pkg["files"]}
    assert files_by_path["SKILL.md"]["kind"] == "skill_md"
    assert files_by_path["SKILL.md"]["editable"] is True
    assert files_by_path["SKILL.md"]["binary"] is False
    assert files_by_path["SKILL.md"]["text"] == original_bytes.decode("utf-8")
    assert files_by_path["references/guide.md"]["kind"] == "text"
    assert files_by_path["references/guide.md"]["editable"] is True
    assert files_by_path["assets/logo.png"]["kind"] == "binary"
    assert files_by_path["assets/logo.png"]["binary"] is True
    assert files_by_path["assets/logo.png"]["editable"] is False
    assert files_by_path["assets/logo.png"]["text"] is None
    assert [item["path"] for item in pkg["files"]] == sorted(files_by_path)

    save_body = {
        "name": "alpha",
        "expected_snapshot": pkg["snapshot"],
        "description": 'Updated "trigger" and \\ path description',
        "body": "# Alpha v2\n\nSee [guide](references/guide.md).\n",
        "file_edits": [
            {"path": "references/new-note.md", "content": "new note body\n"},
            {"path": "references/guide.md", "content": "# Guide v2\n"},
        ],
        "remove_files": ["references/old.md"],
    }
    status, saved = call(port, "POST", "/api/skills/save", body=save_body)
    assert status == 200, saved
    assert saved["saved"] is True
    assert saved["audit"]["status"] == "ok"
    assert saved["snapshot"] != pkg["snapshot"]
    bak1 = saved["backup_id"]
    assert isinstance(bak1, str) and bak1.startswith("bak_")
    assert len(saved["matrix"]["library"]) >= 3
    assert saved["package"]["backups"][0]["backup_id"] == bak1
    assert len(saved["package"]["backups"][0]) == 4  # only safe fields, no paths

    assert (skill_dir / "references" / "new-note.md").read_text(encoding="utf-8") == "new note body\n"
    assert not (skill_dir / "references" / "old.md").exists()
    md_after_save1 = skill_md_path.read_text(encoding="utf-8")
    assert 'description: "Updated \\"trigger\\" and \\\\ path description"' in md_after_save1
    assert "license: MIT" in md_after_save1 and "metadata: studio-fixture" in md_after_save1
    assert "---\n\n# Alpha v2\n" in md_after_save1

    # Backup folder holds exact original SKILL.md bytes; journal stores no absolute paths.
    backup_md = workspace / ".organon" / "backups" / "skill-edits" / bak1 / "alpha" / "SKILL.md"
    assert backup_md.read_bytes() == original_bytes
    journal_text = (workspace / ".organon" / "skill-backups.json").read_text(encoding="utf-8")
    assert "organon.skill-backups.v1" in journal_text
    assert str(workspace) not in journal_text
    assert str(library) not in journal_text
    assert str(ui_env["root"]) not in journal_text

    # Stale expected_snapshot -> 409 stale_plan, disk untouched.
    status, stale = call(port, "POST", "/api/skills/save", body=save_body)
    assert status == 409, stale
    assert stale["error"] == "stale_plan"
    assert skill_md_path.read_text(encoding="utf-8") == md_after_save1

    # Undo save 1 -> restores exact original SKILL.md and removed files, drops added ones.
    status, undone = call(
        port,
        "POST",
        "/api/skills/undo-save",
        body={"backup_id": bak1, "name": "alpha"},
    )
    assert status == 200, undone
    assert undone["restored"] is True
    assert undone["snapshot"] == pkg["snapshot"]
    assert undone["package"]["snapshot"] == pkg["snapshot"]
    assert skill_md_path.read_bytes() == original_bytes
    assert (skill_dir / "references" / "old.md").is_file()
    assert not (skill_dir / "references" / "new-note.md").exists()

    # Save V2 then V3, restore bak_v2, then undo the restore via pre_restore_backup_id.
    status, s2 = call(
        port,
        "POST",
        "/api/skills/save",
        body={
            "name": "alpha",
            "expected_snapshot": pkg["snapshot"],
            "description": "Version two description",
            "body": "Follow [guide](references/guide.md).\n",
        },
    )
    assert status == 200, s2
    status, s3 = call(
        port,
        "POST",
        "/api/skills/save",
        body={
            "name": "alpha",
            "expected_snapshot": s2["snapshot"],
            "description": "Version three description",
            "body": "Follow [guide](references/guide.md).\n",
        },
    )
    assert status == 200, s3

    status, restored = call(
        port,
        "POST",
        "/api/skills/restore",
        body={"name": "alpha", "backup_id": s2["backup_id"]},
    )
    assert status == 200, restored
    assert restored["restored"] is True
    assert restored["snapshot"] == pkg["snapshot"]
    pre_restore_id = restored["pre_restore_backup_id"]
    assert isinstance(pre_restore_id, str) and pre_restore_id != s2["backup_id"]
    assert skill_md_path.read_bytes() == original_bytes

    status, undo_restore = call(
        port,
        "POST",
        "/api/skills/undo-save",
        body={"backup_id": pre_restore_id, "name": "alpha"},
    )
    assert status == 200, undo_restore
    assert undo_restore["snapshot"] == s3["snapshot"]
    assert "Version three description" in skill_md_path.read_text(encoding="utf-8")

    # Repeating that undo is now stale (state moved past entry.snapshot_after).
    status, stale_undo = call(
        port,
        "POST",
        "/api/skills/undo-save",
        body={"backup_id": pre_restore_id, "name": "alpha"},
    )
    assert status == 409, stale_undo
    assert stale_undo["error"] == "stale_plan"


def test_skill_edit_traversal_guards_and_external_edit_protection(ui_env):
    port = ui_env["port"]
    root = ui_env["root"]
    library = ui_env["library"]
    workspace = ui_env["workspace"]
    skill_dir = library / "alpha"
    original_bytes = (skill_dir / "SKILL.md").read_bytes()
    _, pkg = call(port, "POST", "/api/skills/read", body={"name": "alpha"})
    snap = pkg["snapshot"]

    base = {"name": "alpha", "expected_snapshot": snap, "description": "Valid desc", "body": "# ok\n"}
    bad_overrides = [
        {"file_edits": [{"path": "../evil.md", "content": "x"}]},
        {"file_edits": [{"path": "/abs-evil.md", "content": "x"}]},
        {"file_edits": [{"path": chr(67) + ":/abs/evil.md", "content": "x"}]},
        {"file_edits": [{"path": ".hidden/x.md", "content": "x"}]},
        {"file_edits": [{"path": "SKILL.md", "content": "x"}]},
        {"file_edits": [{"path": "a/b/c/d.md", "content": "x"}]},
        {"file_edits": [{"path": "scripts/run.exe", "content": "x"}]},
        {"file_edits": [{"path": "references" + chr(92) + "evil.md", "content": "x"}]},
        {"remove_files": ["SKILL.md"]},
        {"remove_files": ["references/does-not-exist.md"]},
        {"description": "   "},
        {"description": ""},
        {"description": "two\nlines"},
        {"extra_frontmatter": ["name: evil-name"]},
        {"extra_frontmatter": ["description: bad"]},
        {"extra_frontmatter": ["missing-colon"]},
        {"extra_frontmatter": ["---"]},
        {"file_edits": [{"path": "references/same.md", "content": "a"}], "remove_files": ["references/same.md"]},
    ]
    for override in bad_overrides:
        body = dict(base)
        body.update(override)
        status, payload = call(port, "POST", "/api/skills/save", body=body)
        assert status in (400, 403), (override, status, payload)
        assert payload["error"] in ("invalid_input", "sandbox_violation")
        assert (skill_dir / "SKILL.md").read_bytes() == original_bytes

    # Missing expected_snapshot -> 400 invalid_input.
    status, payload = call(
        port,
        "POST",
        "/api/skills/save",
        body={"name": "alpha", "description": "x", "body": "y"},
    )
    assert status == 400 and payload["error"] == "invalid_input"
    assert not (library / "evil.md").exists()
    assert not (workspace / "evil.md").exists()
    assert not (root / "evil.md").exists()

    # Junction/symlink directory escape inside skill must never write outside.
    outside = root / "outside-target"
    outside.mkdir(parents=True, exist_ok=True)
    link_path = skill_dir / "references" / "escape-link"
    if make_dir_link(outside, link_path) is not None:
        status, payload = call(
            port,
            "POST",
            "/api/skills/save",
            body={
                **base,
                "file_edits": [{"path": "references/escape-link/evil.md", "content": "x"}],
            },
        )
        assert status in (400, 403), payload
        assert payload["error"] == "sandbox_violation"
        assert not (outside / "evil.md").exists()

    # External disk edit after save blocks undo_save with 409 and preserves external edit.
    status, saved = call(
        port,
        "POST",
        "/api/skills/save",
        body={**base, "body": "# After save\n"},
    )
    assert status == 200, saved
    external_edit = "# External user edit after save\n"
    (skill_dir / "SKILL.md").write_text(external_edit, encoding="utf-8")
    status, undo_err = call(
        port,
        "POST",
        "/api/skills/undo-save",
        body={"backup_id": saved["backup_id"], "name": "alpha"},
    )
    assert status == 409, undo_err
    assert undo_err["error"] == "stale_plan"
    assert (skill_dir / "SKILL.md").read_text(encoding="utf-8") == external_edit

    # Wrong-skill guard and not_found errors.
    status, wrong_skill = call(
        port,
        "POST",
        "/api/skills/undo-save",
        body={"backup_id": saved["backup_id"], "name": "beta"},
    )
    assert status == 400 and wrong_skill["error"] == "invalid_input"
    status, not_found = call(port, "POST", "/api/skills/read", body={"name": "missing-skill"})
    assert status == 404 and not_found["error"] == "not_found"
    status, bad_name = call(port, "POST", "/api/skills/read", body={"name": "../escape"})
    assert status in (400, 404) and bad_name["error"] in ("invalid_input", "not_found")


def test_pure_toggle_over_http_preserves_drifted_neighbors_and_skips_noop_txn(ui_env):
    port = ui_env["port"]
    library = ui_env["library"]
    workspace = ui_env["workspace"]
    t1 = register_target(port, workspace, "t1")
    shutil.copytree(library / "alpha", t1 / "alpha")
    shutil.copytree(library / "beta", t1 / "beta")
    drift_marker = "\nLOCAL-DRIFT-NEVER-OVERWRITE\n"
    (t1 / "alpha" / "SKILL.md").write_text(
        (t1 / "alpha" / "SKILL.md").read_text(encoding="utf-8") + drift_marker,
        encoding="utf-8",
    )

    status, hist0 = call(port, "GET", "/api/history")
    assert status == 200 and hist0["transactions"] == []

    status, off_beta = call(
        port,
        "POST",
        "/api/toggle",
        body={"target_id": "t1", "remove_skills": ["beta"], "link_mode": "copy", "prune_managed": False},
    )
    assert status == 200, off_beta
    assert off_beta["noop"] is False
    assert isinstance(off_beta["txn_id"], str) and off_beta["txn_id"].startswith("txn_")
    assert isinstance(off_beta["matrix"], dict) and "library" in off_beta["matrix"]
    assert off_beta["applied"]["remove"] == 1
    assert off_beta["applied"]["add"] == 0
    assert off_beta["applied"]["update"] == 0
    assert off_beta["applied"]["unchanged"] == 0
    assert not (t1 / "beta").exists()
    assert drift_marker in (t1 / "alpha" / "SKILL.md").read_text(encoding="utf-8")

    # Repeating the same toggle is a noop and writes NO extra transaction.
    status, again = call(
        port,
        "POST",
        "/api/toggle",
        body={"target_id": "t1", "remove_skills": ["beta"], "link_mode": "copy"},
    )
    assert status == 200, again
    assert again["noop"] is True
    assert again["txn_id"] is None
    assert "matrix" in again
    status, hist1 = call(port, "GET", "/api/history")
    assert len(hist1["transactions"]) == 1
    assert hist1["transactions"][0]["remove"] == 1
    assert hist1["transactions"][0]["update"] == 0

    # Incremental add gamma only; alpha drift and beta off untouched.
    status, add_gamma = call(
        port,
        "POST",
        "/api/toggle",
        body={"target_id": "t1", "add_skills": ["gamma"], "link_mode": "copy"},
    )
    assert status == 200 and add_gamma["noop"] is False
    assert add_gamma["applied"]["add"] == 1 and add_gamma["applied"]["update"] == 0
    assert (t1 / "gamma" / "SKILL.md").is_file()
    assert not (t1 / "beta").exists()
    assert drift_marker in (t1 / "alpha" / "SKILL.md").read_text(encoding="utf-8")

    # add_skills on already-mounted drifted alpha never overwrites drift.
    status, add_alpha = call(
        port,
        "POST",
        "/api/toggle",
        body={"target_id": "t1", "add_skills": ["alpha"], "link_mode": "copy"},
    )
    assert status == 200 and add_alpha["noop"] is True and add_alpha["txn_id"] is None
    assert drift_marker in (t1 / "alpha" / "SKILL.md").read_text(encoding="utf-8")

    status, plan_alpha = call(
        port,
        "POST",
        "/api/plan",
        body={"target_id": "t1", "add_skills": ["alpha"], "link_mode": "copy"},
    )
    assert status == 200
    assert plan_alpha["summary"] == {"add": 0, "update": 0, "unchanged": 1, "remove": 0}
    assert len(plan_alpha["actions"]) == 1
    assert plan_alpha["actions"][0]["skill"] == "alpha"
    assert plan_alpha["actions"][0]["reason"] == "Already enabled on target"
    assert_summary_equals_actions(plan_alpha)
    change = plan_alpha["selection"]["changes"][0]
    assert "add_skills" in change and change["add_skills"] == ["alpha"]
    assert "update_skills" not in change and change.get("skills") is None

    # Legacy full-set skills request serializes byte-compatible selection (no new keys).
    status, legacy_plan = call(
        port,
        "POST",
        "/api/plan",
        body={"target_id": "t1", "skills": ["alpha"], "link_mode": "copy"},
    )
    assert status == 200
    legacy_change = legacy_plan["selection"]["changes"][0]
    assert "add_skills" not in legacy_change and "update_skills" not in legacy_change
    assert legacy_plan["summary"]["update"] == 1  # drifted alpha
    assert legacy_plan["summary"]["remove"] == 1  # gamma not_selected
    assert_summary_equals_actions(legacy_plan)

    # Explicit update_skills updates alpha only; undo restores prior drifted state.
    status, upd_alpha = call(
        port,
        "POST",
        "/api/toggle",
        body={"target_id": "t1", "update_skills": ["alpha"], "link_mode": "copy"},
    )
    assert status == 200 and upd_alpha["noop"] is False
    assert upd_alpha["applied"]["update"] == 1 and upd_alpha["applied"]["remove"] == 0
    alpha_lib_md = (library / "alpha" / "SKILL.md").read_text(encoding="utf-8")
    assert (t1 / "alpha" / "SKILL.md").read_text(encoding="utf-8") == alpha_lib_md

    status, undone = call(port, "POST", "/api/undo", body={"txn_id": upd_alpha["txn_id"]})
    assert status == 200 and undone["undone"] is True
    assert drift_marker in (t1 / "alpha" / "SKILL.md").read_text(encoding="utf-8")

    # Link-only unlink: linked target removal leaves library source intact.
    t2 = register_target(port, workspace, "t2")
    if make_dir_link(library / "beta", t2 / "beta") is not None:
        status, rm_link = call(
            port,
            "POST",
            "/api/toggle",
            body={"target_id": "t2", "remove_skills": ["beta"], "link_mode": "link"},
        )
        assert status == 200 and rm_link["noop"] is False and rm_link["applied"]["remove"] == 1
        assert not (t2 / "beta").exists() and not (t2 / "beta").is_symlink()
        assert (library / "beta" / "SKILL.md").is_file()

    # Unknown skill name in add_skills rejected via /api/toggle (400).
    status, bad_skill = call(
        port,
        "POST",
        "/api/toggle",
        body={"target_id": "t1", "add_skills": ["not-in-library"]},
    )
    assert status == 400 and bad_skill["error"] == "invalid_input"


def test_layered_library_cli_matrix_tokens_and_opencode_discovery(ui_env):
    root = ui_env["root"]
    library = ui_env["library"]
    workspace = ui_env["workspace"]

    write_clean_skill(library / "packs" / "group-a", "nested-skill", "Nested pack description", "Nested body.")
    write_clean_skill(library, "flat-extra", "Flat extra description", "Flat extra body.")
    write(library / "packs" / "packs.yaml", "groups: []\n")
    write_clean_skill(library / "hidden", ".hidden-skill", "Hidden skill", "Hidden.")
    write_clean_skill(library / ".hidden-pack", "inner-skill", "Hidden parent", "Hidden.")
    write_clean_skill(library / "node_modules", "dep-skill", "Node dep skill", "Dep.")
    write_clean_skill(library / "packs" / "a" / "b", "depth-four", "Too deep skill", "Deep.")
    write_clean_skill(library / "flat-extra" / "references", "example", "Inner example", "Example.")

    external_farm = write_clean_skill(root, "farm-link", "Symlink farm skill", "Farm body.")
    assert make_dir_link(external_farm, library / "farm-link") is not None

    empty_home = root / "empty-home"
    empty_home.mkdir(parents=True, exist_ok=True)
    m = run_cli(
        "hub",
        "matrix",
        "--library",
        str(library),
        "--workspace",
        str(workspace),
        "--home",
        str(empty_home),
    )
    dir_names = sorted(item["dir_name"] for item in m["library"])
    assert dir_names == [
        "alpha",
        "beta",
        "farm-link",
        "flat-extra",
        "gamma",
        "packs/group-a/nested-skill",
    ]
    names = sorted(item["name"] for item in m["library"])
    assert names == [
        "alpha",
        "beta",
        "farm-link",
        "flat-extra",
        "gamma",
        "nested-skill",
    ]
    nested_entry = next(item for item in m["library"] if item["name"] == "nested-skill")
    assert nested_entry["dir_name"] == "packs/group-a/nested-skill"
    assert nested_entry["audit"]["status"] == "ok"
    assert (library / nested_entry["dir_name"] / "SKILL.md").is_file()
    farm_entry = next(item for item in m["library"] if item["name"] == "farm-link")
    assert farm_entry["audit"]["status"] == "ok"
    gamma_entry = next(item for item in m["library"] if item["name"] == "gamma")
    expected_desc_tokens = (len(gamma_entry["description"].encode("utf-8")) + 3) // 4
    assert gamma_entry["est_desc_tokens"] == expected_desc_tokens
    assert gamma_entry["est_desc_tokens"] != (len(gamma_entry["description"]) + 3) // 4
    assert not any(c["type"] == "name_mismatch" for c in m["conflicts"])

    # OpenCode singular `skill` variants discovered alongside `skills` with unique ids.
    fake_home = root / "fake-home"
    for rel in [".opencode/skill", ".config/opencode/skills", ".config/opencode/skill"]:
        (fake_home / rel).mkdir(parents=True, exist_ok=True)
    disc = run_cli("hub", "discover", "--home", str(fake_home))
    oc_targets = [t for t in disc["targets"] if t["kind"] == "opencode"]
    assert len(oc_targets) == 3
    ids = [t["id"] for t in oc_targets]
    assert len(set(ids)) == 3
    assert ids[0] == "opencode"
    def norm_dir(p):
        s = str(p).removeprefix("\\\\?\\")
        return os.path.normcase(os.path.normpath(s))

    found_dirs = {norm_dir(t["skills_dir"]) for t in oc_targets}
    expected_dirs = {
        norm_dir(fake_home / ".opencode" / "skill"),
        norm_dir(fake_home / ".config" / "opencode" / "skills"),
        norm_dir(fake_home / ".config" / "opencode" / "skill"),
    }
    assert found_dirs == expected_dirs


def test_import_skill_over_http(ui_env):
    port = ui_env["port"]
    root = ui_env["root"]
    library = ui_env["library"]
    workspace = ui_env["workspace"]

    source = workspace / "external-imports" / "SourceFolder"
    write(
        source / "SKILL.md",
        skill_md("source-name", "Imported skill description", "# Imported\n\nBody text.", "license: MIT"),
    )
    write(source / "scripts" / "helper.py", "print('ok')\n")
    write(source / "__pycache__" / "helper.cpython-314.pyc", b"\x00\x01")

    status, imported = call(
        port,
        "POST",
        "/api/skills/import",
        body={"source_dir": str(source), "name": "imported-pack-skill"},
    )
    assert status == 200, imported
    assert imported["imported"] is True
    assert imported["name"] == "imported-pack-skill"
    dest = library / "imported-pack-skill"
    assert (dest / "SKILL.md").is_file()
    assert (dest / "LICENSE").is_file()  # copied from workspace LICENSE
    assert not (dest / "__pycache__").exists()
    text = (dest / "SKILL.md").read_text(encoding="utf-8")
    assert "name: imported-pack-skill" in text and "name: source-name" not in text
    assert 'description: "Imported skill description"' in text
    assert imported["package"]["name"] == "imported-pack-skill"
    assert imported["package"]["audit"]["status"] == "ok"
    assert any(item["name"] == "imported-pack-skill" for item in imported["matrix"]["library"])

    # Duplicate refused (400 invalid_input).
    status, dup = call(
        port,
        "POST",
        "/api/skills/import",
        body={"source_dir": str(source), "name": "imported-pack-skill"},
    )
    assert status == 400 and dup["error"] == "invalid_input"

    # Non-skill folder lacking SKILL.md -> 400.
    non_skill = workspace / "no-skill-here"
    non_skill.mkdir()
    status, payload = call(port, "POST", "/api/skills/import", body={"source_dir": str(non_skill)})
    assert status == 400 and payload["error"] == "invalid_input"

    # Relative `..` source path escaping all allowed roots refused (403 sandbox_violation).
    # (ui allowed_roots include user home, so escape past home to the filesystem anchor.)
    rel_outside = os.path.relpath(Path(workspace.anchor), workspace)
    status, payload = call(
        port,
        "POST",
        "/api/skills/import",
        body={"source_dir": rel_outside},
    )
    assert status == 403 and payload["error"] == "sandbox_violation"

    # Source already inside library refused.
    status, payload = call(
        port,
        "POST",
        "/api/skills/import",
        body={"source_dir": str(library / "alpha")},
    )
    assert status == 400 and payload["error"] == "invalid_input"

    # Explicit user-supplied absolute path outside workspace is allowed.
    outside_abs = write_clean_skill(root, "outside-abs-skill", "Outside absolute skill")
    status, abs_import = call(
        port,
        "POST",
        "/api/skills/import",
        body={"source_dir": str(outside_abs)},
    )
    assert status == 200, abs_import
    assert abs_import["name"] == "outside-abs-skill"
    assert abs_import["package"]["audit"]["status"] == "ok"


def test_nested_library_skill_edit_and_toggle_end_to_end(ui_env):
    port = ui_env["port"]
    library = ui_env["library"]
    workspace = ui_env["workspace"]
    nested_folder = write_clean_skill(
        library / "packs" / "team",
        "nested-skill",
        "Nested team skill description",
        "Nested original body.",
    )
    original_bytes = (nested_folder / "SKILL.md").read_bytes()

    status, pkg = call(port, "POST", "/api/skills/read", body={"name": "nested-skill"})
    assert status == 200 and pkg["dir_name"] == "packs/team/nested-skill"
    assert pkg["audit"]["status"] == "ok"

    # Also resolvable by exact dir_name.
    status, pkg_by_rel = call(port, "POST", "/api/skills/read", body={"name": "packs/team/nested-skill"})
    assert status == 200 and pkg_by_rel["snapshot"] == pkg["snapshot"]

    status, saved = call(
        port,
        "POST",
        "/api/skills/save",
        body={
            "name": "nested-skill",
            "expected_snapshot": pkg["snapshot"],
            "description": "Nested edited description",
            "body": "Nested edited body.",
        },
    )
    assert status == 200 and saved["audit"]["status"] == "ok"
    assert "Nested edited body." in (nested_folder / "SKILL.md").read_text(encoding="utf-8")
    assert not (library / "nested-skill").exists()

    status, undone = call(
        port,
        "POST",
        "/api/skills/undo-save",
        body={"backup_id": saved["backup_id"], "name": "nested-skill"},
    )
    assert status == 200 and undone["restored"] is True
    assert (nested_folder / "SKILL.md").read_bytes() == original_bytes

    t1 = register_target(port, workspace, "nested-t1")
    status, toggled = call(
        port,
        "POST",
        "/api/toggle",
        body={"target_id": "nested-t1", "add_skills": ["nested-skill"], "link_mode": "copy"},
    )
    assert status == 200 and toggled["noop"] is False and toggled["applied"]["add"] == 1
    assert (t1 / "nested-skill" / "SKILL.md").is_file()
    row = next(r for r in toggled["matrix"]["matrix_rows"] if r["name"] == "nested-skill")
    assert row["per_target"]["nested-t1"]["status"] == "synced"

    status, removed = call(
        port,
        "POST",
        "/api/toggle",
        body={"target_id": "nested-t1", "remove_skills": ["nested-skill"], "link_mode": "copy"},
    )
    assert status == 200 and removed["noop"] is False and removed["applied"]["remove"] == 1
    assert not (t1 / "nested-skill").exists()
    assert (nested_folder / "SKILL.md").read_bytes() == original_bytes

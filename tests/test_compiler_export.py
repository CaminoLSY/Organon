"""End-to-end CLI tests for the skill compiler exporters and Git publisher.

The tests drive the built ``organon`` binary (set ``ORGANON_BIN`` or build the
release binary) and verify archives with Python's ``zipfile`` module, check the
degradation confirmation gate, verify deterministic output and exercise
``publish-github`` against local-only temporary Git repositories.
"""
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

import pytest

REPOSITORY = Path(__file__).resolve().parents[1]
LICENSE_TEXT = (
    "MIT License\n\n"
    "Permission is hereby granted, free of charge, to any person obtaining a copy\n"
    "of this software and associated documentation files (the \"Software\"), to deal\n"
    "in the Software without restriction, including without limitation the rights\n"
    "to use, copy, modify, merge, publish, distribute, sublicense, and/or sell\n"
    "copies of the Software, and to permit persons to whom the Software is\n"
    "furnished to do so, subject to the following conditions:\n\n"
    "THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND.\n"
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


def skill_md(name, description, body):
    return f'---\nname: {name}\ndescription: "{description}"\n---\n\n{body}\n'


def build_workspace(root):
    workspace = root / "workspace"
    library = workspace / "examples"
    write(
        library / "plain-skill" / "SKILL.md",
        skill_md(
            "plain-skill",
            "Plain markdown skill with a guide",
            "Follow the guide closely.\n\nSee [guide](references/guide.md).",
        ),
    )
    write(library / "plain-skill" / "LICENSE", LICENSE_TEXT)
    write(
        library / "plain-skill" / "references" / "guide.md",
        "# Guide\n\nStep one: read the notes.\n",
    )
    write(
        library / "script-skill" / "SKILL.md",
        skill_md(
            "script-skill",
            "Skill with a Python helper",
            "Run `python scripts/helper.py`.",
        ),
    )
    write(library / "script-skill" / "LICENSE", LICENSE_TEXT)
    write(
        library / "script-skill" / "scripts" / "helper.py",
        "import json\nprint(json.dumps({'ok': True}))\n",
    )
    # Non-published junk that must never be bundled or copied.
    write(library / "script-skill" / "__pycache__" / "helper.cpython-312.pyc", b"\x00\x01\x02")
    write(library / "script-skill" / "scripts" / "helper.pyc", b"\x00\x01\x02")
    write(library / "script-skill" / ".DS_Store", b"\x00\x01\x02")
    write(
        library / "shell-skill" / "SKILL.md",
        skill_md("shell-skill", "Skill with a shell script", "Runs a shell helper."),
    )
    write(library / "shell-skill" / "LICENSE", LICENSE_TEXT)
    shell_shebang = "#" + "!" + "/bin/sh\n"
    write(library / "shell-skill" / "scripts" / "run.sh", shell_shebang + "echo hello\n")
    # The absolute home path is assembled at runtime so no literal local path
    # appears in this repository file.
    local_path = "/" + "Us" + "ers" + "/alice/notes.csv"
    write(
        library / "dirty-skill" / "SKILL.md",
        skill_md("dirty-skill", "Skill reading a local file", "Reads local data."),
    )
    write(library / "dirty-skill" / "LICENSE", LICENSE_TEXT)
    write(
        library / "dirty-skill" / "scripts" / "read.py",
        "DATA = " + repr(local_path) + "\nprint(open(DATA).read())\n",
    )
    return workspace, library


def run_cli(workspace, *arguments, timeout=120):
    args = [str(a) for a in arguments]
    # Pin workspace root explicitly: on Linux/macOS system temp lives outside $HOME,
    # so relative out_dir / repo_dir (resolved against cwd) must be allowed via --workspace.
    if "--workspace" not in args:
        args.extend(["--workspace", str(workspace)])
    return subprocess.run(
        [str(BINARY), *args],
        cwd=str(workspace),
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
        check=False,
    )


def export_json(workspace, *arguments):
    result = run_cli(workspace, "export", *arguments)
    assert result.returncode == 0, result.stderr
    return json.loads(result.stdout)


def test_skill_zip_export_gates_partial_and_is_byte_deterministic():
    with tempfile.TemporaryDirectory(prefix="organon-export-") as directory:
        workspace, library = build_workspace(Path(directory))

        preview = export_json(
            workspace,
            "--format",
            "skill_zip",
            "--skills",
            "shell-skill",
            "--library",
            library,
            "--out-dir",
            "out-skill",
        )
        assert preview["needs_confirmation"] is True
        assert preview["format"] == "skill_zip"
        assert preview["summary"] == {"skill_count": 1, "degradation_count": len(preview["degradations"])}
        assert preview["degradations"]
        assert any(
            entry["reason_code"] == "script_runtime_unverified_in_cloud_sandbox"
            for entry in preview["degradations"]
        )
        assert "https://claude.ai/plugins" in preview["import_instructions"]
        assert not (workspace / "out-skill").exists()

        exported = export_json(
            workspace,
            "--format",
            "skill_zip",
            "--skills",
            "shell-skill",
            "--allow-partial",
            "--library",
            library,
            "--out-dir",
            "out-skill",
        )
        assert exported["needs_confirmation"] is False
        assert exported["format"] == "skill_zip"
        assert exported["import_url"] == "https://claude.ai/plugins"
        files = exported["files"]
        assert len(files) == 1
        assert files[0]["name"] == "shell-skill.zip"
        archive_path = Path(files[0]["path"])
        raw = archive_path.read_bytes()
        assert hashlib.sha256(raw).hexdigest() == files[0]["sha256"]
        assert len(raw) == files[0]["size_bytes"]
        with zipfile.ZipFile(archive_path) as archive:
            assert archive.testzip() is None
            names = archive.namelist()
            assert names == sorted(names)
            assert names == [
                "shell-skill/LICENSE",
                "shell-skill/SKILL.md",
                "shell-skill/scripts/run.sh",
            ]
            assert archive.read("shell-skill/SKILL.md") == (
                library / "shell-skill" / "SKILL.md"
            ).read_bytes()
            assert archive.read("shell-skill/scripts/run.sh") == (
                library / "shell-skill" / "scripts" / "run.sh"
            ).read_bytes()
            for info in archive.infolist():
                assert info.date_time == (1980, 1, 1, 0, 0, 0)
                assert info.compress_type == zipfile.ZIP_STORED
                assert info.flag_bits & 0x800
                assert (info.external_attr >> 16) & 0o777 == 0o644
                assert info.create_system == 3

        # Same request twice into separate directories produces byte-identical archives.
        second = export_json(
            workspace,
            "--format",
            "skill_zip",
            "--skills",
            "shell-skill",
            "--allow-partial",
            "--library",
            library,
            "--out-dir",
            "out-skill-2",
        )
        assert second["files"][0]["sha256"] == files[0]["sha256"]
        assert Path(second["files"][0]["path"]).read_bytes() == raw

        # Markdown-only skill exports without confirmation and keeps references and LICENSE.
        plain = export_json(
            workspace,
            "--format",
            "skill_zip",
            "--skills",
            "plain-skill",
            "--library",
            library,
            "--out-dir",
            "out-plain",
        )
        assert plain["needs_confirmation"] is False
        assert plain["degradations"] == []
        instructions = plain["import_instructions"]
        for url in (
            "https://claude.ai/plugins",
            "https://chatgpt.com/plugins",
            "https://claude.ai/settings/capabilities",
        ):
            assert url in instructions
        with zipfile.ZipFile(Path(plain["files"][0]["path"])) as archive:
            assert archive.testzip() is None
            assert archive.namelist() == [
                "plain-skill/LICENSE",
                "plain-skill/SKILL.md",
                "plain-skill/references/guide.md",
            ]


def test_plugin_zip_manifest_readme_and_security_rules():
    with tempfile.TemporaryDirectory(prefix="organon-export-") as directory:
        workspace, library = build_workspace(Path(directory))

        gated = export_json(
            workspace,
            "--format",
            "plugin_zip",
            "--plugin-name",
            "my-bundle",
            "--skills",
            "plain-skill,shell-skill",
            "--library",
            library,
            "--out-dir",
            "out-plugin-gated",
        )
        assert gated["needs_confirmation"] is True
        assert not (workspace / "out-plugin-gated").exists()

        exported = export_json(
            workspace,
            "--format",
            "plugin_zip",
            "--plugin-name",
            "my-bundle",
            "--skills",
            "plain-skill,script-skill",
            "--library",
            library,
            "--out-dir",
            "out-plugin",
        )
        assert exported["needs_confirmation"] is False
        assert exported["format"] == "plugin_zip"
        assert exported["import_url"] == "https://claude.ai/plugins"
        assert len(exported["files"]) == 1
        assert exported["files"][0]["name"] == "my-bundle.zip"
        archive_path = Path(exported["files"][0]["path"])
        assert hashlib.sha256(archive_path.read_bytes()).hexdigest() == exported["files"][0]["sha256"]
        with zipfile.ZipFile(archive_path) as archive:
            assert archive.testzip() is None
            names = archive.namelist()
            assert names == sorted(names)
            assert ".claude-plugin/plugin.json" in names
            assert "README.md" in names
            assert "LICENSE" in names
            assert "skills/plain-skill/SKILL.md" in names
            assert "skills/plain-skill/references/guide.md" in names
            assert "skills/script-skill/scripts/helper.py" in names
            assert not any(name.startswith("bin/") for name in names)
            assert [name for name in names if name.startswith(".claude-plugin/")] == [
                ".claude-plugin/plugin.json"
            ]
            assert not any(
                "__pycache__" in name or name.endswith(".pyc") or ".DS_Store" in name for name in names
            )
            manifest = json.loads(archive.read(".claude-plugin/plugin.json").decode("utf-8"))
            assert manifest == {
                "name": "my-bundle",
                "displayName": "My Bundle",
                "version": "0.1.0",
                "description": "Bundle of 2 skills exported by Organon",
                "license": "MIT",
            }
            readme = archive.read("README.md").decode("utf-8")
            assert len(readme.split()) >= 40
            assert "plain-skill" in readme and "script-skill" in readme
            assert archive.read("LICENSE") == (library / "script-skill" / "LICENSE").read_bytes()

        repeat = export_json(
            workspace,
            "--format",
            "plugin_zip",
            "--plugin-name",
            "my-bundle",
            "--skills",
            "plain-skill,script-skill",
            "--library",
            library,
            "--out-dir",
            "out-plugin-repeat",
        )
        assert repeat["files"][0]["sha256"] == exported["files"][0]["sha256"]

        bad_name = run_cli(
            workspace,
            "export",
            "--format",
            "plugin_zip",
            "--plugin-name",
            "Not_Kebab",
            "--skills",
            "plain-skill",
            "--library",
            library,
        )
        assert bad_name.returncode == 2
        assert "invalid_input" in bad_name.stderr


def test_marketplace_export_claude_codex_and_managed_directory():
    with tempfile.TemporaryDirectory(prefix="organon-export-") as directory:
        workspace, library = build_workspace(Path(directory))

        result = export_json(
            workspace,
            "--format",
            "marketplace",
            "--plugin-name",
            "my-bundle",
            "--skills",
            "plain-skill,script-skill",
            "--library",
            library,
            "--out-dir",
            "mp-claude",
        )
        assert result["needs_confirmation"] is False
        assert result["marketplace_format"] == "claude"
        assert result["marketplace_manifest_rel"] == ".claude-plugin/marketplace.json"
        target = Path(result["directory"]).resolve()
        assert target == (workspace / "mp-claude" / "organon-marketplace").resolve()
        manifest = json.loads((target / ".claude-plugin" / "marketplace.json").read_text(encoding="utf-8"))
        assert manifest == {
            "name": "my-bundle",
            "plugins": [{"name": "my-bundle", "source": "./plugins/my-bundle"}],
        }
        plugin_dir = target / "plugins" / "my-bundle"
        plugin_manifest = json.loads(
            (plugin_dir / ".claude-plugin" / "plugin.json").read_text(encoding="utf-8")
        )
        assert set(plugin_manifest) == {"name", "displayName", "version", "description", "license"}
        assert plugin_manifest["name"] == "my-bundle"
        assert plugin_manifest["displayName"] == "My Bundle"
        assert plugin_manifest["version"] == "0.1.0"
        assert plugin_manifest["license"] == "MIT"
        assert (plugin_dir / "skills" / "plain-skill" / "SKILL.md").is_file()
        assert (plugin_dir / "skills" / "script-skill" / "scripts" / "helper.py").is_file()
        assert not (plugin_dir / "skills" / "script-skill" / "__pycache__").exists()
        assert not (plugin_dir / "skills" / "script-skill" / ".DS_Store").exists()
        assert len((plugin_dir / "README.md").read_text(encoding="utf-8").split()) >= 40
        assert len((target / "README.md").read_text(encoding="utf-8").split()) >= 40
        assert (target / "LICENSE").is_file()
        assert (plugin_dir / "LICENSE").is_file()
        marker = json.loads((target / "ORGANON_MARKETPLACE.json").read_text(encoding="utf-8"))
        assert marker["schema"] == "organon.marketplace.v1"
        file_names = {entry["name"] for entry in result["files"]}
        assert ".claude-plugin/marketplace.json" in file_names
        assert "plugins/my-bundle/.claude-plugin/plugin.json" in file_names
        for entry in result["files"]:
            assert hashlib.sha256(Path(entry["path"]).read_bytes()).hexdigest() == entry["sha256"]
            assert Path(entry["path"]).stat().st_size == entry["size_bytes"]
        instructions = result["import_instructions"]
        assert "https://claude.ai/plugins" in instructions
        assert (
            "https://help.openai.com/en/articles/20001504-importing-and-syncing-plugin-marketplaces-from-github"
            in instructions
        )

        # Managed re-export replaces the previous tree (marker present).
        again = export_json(
            workspace,
            "--format",
            "marketplace",
            "--plugin-name",
            "my-bundle",
            "--skills",
            "plain-skill",
            "--library",
            library,
            "--out-dir",
            "mp-claude",
        )
        assert again["needs_confirmation"] is False
        assert not (target / "plugins" / "my-bundle" / "skills" / "script-skill").exists()

        # Native Codex marketplace layout; shell scripts do not block the export.
        codex = export_json(
            workspace,
            "--format",
            "marketplace",
            "--marketplace-format",
            "codex",
            "--plugin-name",
            "codex-bundle",
            "--skills",
            "plain-skill,shell-skill",
            "--library",
            library,
            "--out-dir",
            "mp-codex",
        )
        assert codex["needs_confirmation"] is False
        assert codex["marketplace_format"] == "codex"
        assert codex["marketplace_manifest_rel"] == ".agents/plugins/marketplace.json"
        assert any(
            entry["reason_code"] == "script_runtime_unverified_in_cloud_sandbox"
            for entry in codex["degradations"]
        )
        assert codex["compatibility_notes"]
        codex_dir = Path(codex["directory"])
        assert not (codex_dir / ".claude-plugin").exists()
        codex_manifest = json.loads(
            (codex_dir / ".agents" / "plugins" / "marketplace.json").read_text(encoding="utf-8")
        )
        assert codex_manifest == {
            "name": "codex-bundle",
            "interface": {"displayName": "Codex Bundle"},
            "plugins": [
                {
                    "name": "codex-bundle",
                    "source": {"source": "local", "path": "./plugins/codex-bundle"},
                }
            ],
        }
        codex_plugin = json.loads(
            (codex_dir / "plugins" / "codex-bundle" / ".codex-plugin" / "plugin.json").read_text(
                encoding="utf-8"
            )
        )
        assert set(codex_plugin) == {"name", "version", "description", "interface"}
        assert set(codex_plugin["interface"]) == {"displayName", "shortDescription"}
        assert "apps" not in codex_plugin
        assert (codex_dir / "plugins" / "codex-bundle" / "skills" / "shell-skill" / "scripts" / "run.sh").is_file()
        assert (
            len((codex_dir / "plugins" / "codex-bundle" / "README.md").read_text(encoding="utf-8").split())
            >= 40
        )

        # Unmanaged non-empty directory is refused and left untouched.
        unmanaged = workspace / "mp-unmanaged" / "organon-marketplace"
        write(unmanaged / "user-file.txt", "keep me")
        refused = run_cli(
            workspace,
            "export",
            "--format",
            "marketplace",
            "--plugin-name",
            "my-bundle",
            "--skills",
            "plain-skill",
            "--library",
            library,
            "--out-dir",
            "mp-unmanaged",
        )
        assert refused.returncode == 2
        assert "unmanaged non-empty directory" in refused.stderr
        assert (unmanaged / "user-file.txt").read_text(encoding="utf-8") == "keep me"
        assert not (unmanaged / "ORGANON_MARKETPLACE.json").exists()

        # Local-path dependency gates marketplace export; allow-partial proceeds.
        gated = export_json(
            workspace,
            "--format",
            "marketplace",
            "--plugin-name",
            "dirty-bundle",
            "--skills",
            "dirty-skill",
            "--library",
            library,
            "--out-dir",
            "mp-gate",
        )
        assert gated["needs_confirmation"] is True
        assert any(entry["reason_code"] == "local_path_dependency" for entry in gated["degradations"])
        assert not (workspace / "mp-gate").exists()
        allowed = export_json(
            workspace,
            "--format",
            "marketplace",
            "--plugin-name",
            "dirty-bundle",
            "--skills",
            "dirty-skill",
            "--allow-partial",
            "--library",
            library,
            "--out-dir",
            "mp-gate",
        )
        assert allowed["needs_confirmation"] is False
        assert (workspace / "mp-gate" / "organon-marketplace" / ".claude-plugin" / "marketplace.json").is_file()


def test_markdown_export_budget_and_degradation_report():
    with tempfile.TemporaryDirectory(prefix="organon-export-") as directory:
        workspace, library = build_workspace(Path(directory))

        preview = export_json(
            workspace,
            "--format",
            "markdown",
            "--skills",
            "plain-skill,script-skill",
            "--library",
            library,
            "--out-dir",
            "md-out",
        )
        assert preview["needs_confirmation"] is True
        assert any(entry["reason_code"] == "scripts_not_executable" for entry in preview["degradations"])
        assert not (workspace / "md-out").exists()

        result = export_json(
            workspace,
            "--format",
            "markdown",
            "--skills",
            "plain-skill,script-skill",
            "--allow-partial",
            "--library",
            library,
            "--out-dir",
            "md-out",
        )
        assert result["needs_confirmation"] is False
        assert [entry["name"] for entry in result["files"]] == [
            "organon-skill-bundle.md",
            "organon-skill-bundle.degradations.json",
        ]
        markdown = (workspace / "md-out" / "organon-skill-bundle.md").read_bytes().decode("utf-8")
        report = json.loads(
            (workspace / "md-out" / "organon-skill-bundle.degradations.json").read_text(encoding="utf-8")
        )
        assert "## Skill: plain-skill" in markdown
        assert "## Skill: script-skill" in markdown
        assert "Step one: read the notes." in markdown
        assert "print(json.dumps" not in markdown
        assert "name: plain-skill\ndescription:" not in markdown
        assert report["budget_bytes"] == 65536
        assert report["used_bytes"] == len(markdown.encode("utf-8"))
        assert any(entry["reason_code"] == "scripts_not_executable" for entry in report["degradations"])
        assert any(
            section["item"] == "scripts/helper.py" and section["status"] == "omitted"
            for section in report["sections"]
        )
        assert any(section["status"] == "omitted" for section in report["omitted"])
        for entry in result["files"]:
            assert hashlib.sha256(Path(entry["path"]).read_bytes()).hexdigest() == entry["sha256"]

        tiny = export_json(
            workspace,
            "--format",
            "markdown",
            "--skills",
            "plain-skill",
            "--plugin-name",
            "tiny-bundle",
            "--budget-bytes",
            "160",
            "--library",
            library,
            "--out-dir",
            "md-tiny",
        )
        assert tiny["needs_confirmation"] is False
        assert [entry["name"] for entry in tiny["files"]] == [
            "tiny-bundle.md",
            "tiny-bundle.degradations.json",
        ]
        tiny_markdown = (workspace / "md-tiny" / "tiny-bundle.md").read_bytes().decode("utf-8")
        tiny_report = json.loads(
            (workspace / "md-tiny" / "tiny-bundle.degradations.json").read_text(encoding="utf-8")
        )
        assert tiny_report["budget_bytes"] == 160
        assert tiny_report["used_bytes"] == len(tiny_markdown.encode("utf-8")) <= 160
        assert tiny_report["omitted"]
        assert any(
            section["status"] in {"truncated", "omitted"} for section in tiny_report["sections"]
        )


def test_publish_github_cli_commit_safety_and_dirty_refusal():
    git = shutil.which("git")
    if git is None:
        pytest.skip("git executable not available")
    with tempfile.TemporaryDirectory(prefix="organon-publish-") as directory:
        workspace, library = build_workspace(Path(directory))
        repo = workspace / "repo"
        repo.mkdir()
        git_env = dict(os.environ, GIT_TERMINAL_PROMPT="0")

        def git_cmd(*arguments):
            return subprocess.run(
                [git, "-C", str(repo), *arguments],
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
                env=git_env,
            )

        assert git_cmd("init", "-q").returncode == 0
        assert git_cmd("config", "user.email", "test@example.invalid").returncode == 0
        assert git_cmd("config", "user.name", "Organon Test").returncode == 0
        assert git_cmd("config", "commit.gpgsign", "false").returncode == 0
        write(repo / "README.md", "# Repo\n")
        assert git_cmd("add", "--", "README.md").returncode == 0
        assert git_cmd("commit", "-q", "-m", "initial").returncode == 0

        # Unrelated untracked work blocks publication unless --allow-dirty is explicit.
        write(repo / "notes.txt", "user work\n")
        dirty = run_cli(
            workspace,
            "publish-github",
            "--repo-dir",
            "repo",
            "--skills",
            "plain-skill",
            "--plugin-name",
            "my-bundle",
            "--library",
            library,
        )
        assert dirty.returncode == 2
        assert "uncommitted changes" in dirty.stderr
        assert (repo / "notes.txt").is_file()
        assert not (repo / ".claude-plugin").exists()

        published = run_cli(
            workspace,
            "publish-github",
            "--repo-dir",
            "repo",
            "--skills",
            "plain-skill,script-skill",
            "--plugin-name",
            "my-bundle",
            "--allow-dirty",
            "--library",
            library,
        )
        assert published.returncode == 0, published.stderr
        payload = json.loads(published.stdout)
        assert payload["needs_confirmation"] is False
        assert payload["repo_dir_label"] == "repo"
        assert payload["committed"] is True
        assert payload["pushed"] is False
        assert payload["status"] == "committed"
        assert len(payload["commit_sha"]) == 40
        assert ".claude-plugin/marketplace.json" in payload["written"]
        assert (repo / ".claude-plugin" / "marketplace.json").is_file()
        assert (repo / "plugins" / "my-bundle" / "skills" / "script-skill" / "scripts" / "helper.py").is_file()
        manifest = json.loads((repo / ".claude-plugin" / "marketplace.json").read_text(encoding="utf-8"))
        assert manifest == {
            "name": "my-bundle",
            "plugins": [{"name": "my-bundle", "source": "./plugins/my-bundle"}],
        }
        assert git_cmd("log", "-1", "--pretty=%s").stdout.strip() == "Update skill marketplace via Organon"
        status = git_cmd("status", "--porcelain").stdout.strip()
        assert status == "?? notes.txt"
        committed_files = git_cmd("show", "--name-only", "--pretty=format:", "HEAD").stdout
        assert all(line.strip() != "notes.txt" for line in committed_files.splitlines())
        (repo / "notes.txt").unlink()

        repeat = run_cli(
            workspace,
            "publish-github",
            "--repo-dir",
            "repo",
            "--skills",
            "plain-skill,script-skill",
            "--plugin-name",
            "my-bundle",
            "--library",
            library,
        )
        assert repeat.returncode == 0, repeat.stderr
        repeat_payload = json.loads(repeat.stdout)
        assert repeat_payload["status"] == "nothing_to_commit"
        assert repeat_payload["committed"] is False
        assert repeat_payload["pushed"] is False
        assert repeat_payload["commit_sha"] == payload["commit_sha"]

        codex = run_cli(
            workspace,
            "publish-github",
            "--repo-dir",
            "repo",
            "--skills",
            "plain-skill",
            "--plugin-name",
            "codex-bundle",
            "--marketplace-format",
            "codex",
            "--library",
            library,
        )
        assert codex.returncode == 0, codex.stderr
        codex_payload = json.loads(codex.stdout)
        assert codex_payload["status"] == "committed"
        codex_manifest = json.loads(
            (repo / ".agents" / "plugins" / "marketplace.json").read_text(encoding="utf-8")
        )
        assert codex_manifest["name"] == "codex-bundle"
        assert codex_manifest["plugins"][0]["source"] == {
            "source": "local",
            "path": "./plugins/codex-bundle",
        }
        assert (repo / "plugins" / "codex-bundle" / ".codex-plugin" / "plugin.json").is_file()

        exported_only = run_cli(
            workspace,
            "publish-github",
            "--repo-dir",
            "repo",
            "--skills",
            "plain-skill",
            "--plugin-name",
            "uncommitted-bundle",
            "--no-commit",
            "--allow-dirty",
            "--library",
            library,
        )
        assert exported_only.returncode == 0, exported_only.stderr
        exported_payload = json.loads(exported_only.stdout)
        assert exported_payload["status"] == "exported_only"
        assert exported_payload["committed"] is False
        assert exported_payload["pushed"] is False
        assert (repo / "plugins" / "uncommitted-bundle" / ".claude-plugin" / "plugin.json").is_file()
        assert git_cmd("rev-parse", "HEAD").stdout.strip() == codex_payload["commit_sha"]

        # --push without a remote fails cleanly after the local commit.
        push = run_cli(
            workspace,
            "publish-github",
            "--repo-dir",
            "repo",
            "--skills",
            "plain-skill",
            "--plugin-name",
            "push-bundle",
            "--push",
            "--allow-dirty",
            "--library",
            library,
        )
        assert push.returncode == 2
        assert "git_push_failed" in push.stderr
        assert "push-bundle" not in push.stdout

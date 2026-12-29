"""End-to-end tests for the `organon ui` loopback HTTP server and shared API.

The server is started on an OS-assigned port with ``--no-open`` and a fixed
test token. Tests exercise static asset serving, Host validation, token
authentication, JSON error handling, the compiler endpoints and the Git
publish endpoint using only local temporary directories.
"""
import hashlib
import http.client
import json
import os
import queue
import shutil
import socket
import subprocess
import tempfile
import threading
import zipfile
from pathlib import Path

import pytest

REPOSITORY = Path(__file__).resolve().parents[1]
TOKEN = "0123456789abcdef" * 4
CSP = (
    "default-src 'self'; script-src 'self'; style-src 'self'; "
    "img-src 'self' data:; connect-src 'self'"
)
LICENSE_TEXT = (
    "MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\n"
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


def skill_md(name, description, body):
    return f'---\nname: {name}\ndescription: "{description}"\n---\n\n{body}\n'


def build_workspace(workspace, library):
    write(
        library / "plain-skill" / "SKILL.md",
        skill_md(
            "plain-skill",
            "Plain markdown skill with a guide",
            "Follow the guide closely.\n\nSee [guide](references/guide.md).",
        ),
    )
    write(library / "plain-skill" / "LICENSE", LICENSE_TEXT)
    write(library / "plain-skill" / "references" / "guide.md", "# Guide\n\nStep one: read the notes.\n")
    write(
        library / "script-skill" / "SKILL.md",
        skill_md("script-skill", "Skill with a Python helper", "Run `python scripts/helper.py`."),
    )
    write(library / "script-skill" / "LICENSE", LICENSE_TEXT)
    write(
        library / "script-skill" / "scripts" / "helper.py",
        "import json\nprint(json.dumps({'ok': True}))\n",
    )
    write(
        library / "shell-skill" / "SKILL.md",
        skill_md("shell-skill", "Skill with a shell script", "Runs a shell helper."),
    )
    write(library / "shell-skill" / "LICENSE", LICENSE_TEXT)
    shell_shebang = "#" + "!" + "/bin/sh\n"
    write(library / "shell-skill" / "scripts" / "run.sh", shell_shebang + "echo hello\n")


@pytest.fixture()
def ui_env():
    with tempfile.TemporaryDirectory(prefix="organon-ui-") as directory:
        workspace = Path(directory) / "workspace"
        library = workspace / "examples"
        build_workspace(workspace, library)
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
                proc.terminate()
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=10)
                raise AssertionError(
                    "ui server did not announce ORGANON_UI_URL; stderr=" + "".join(lines)
                )
            assert url_line.startswith("ORGANON_UI_URL=http://127.0.0.1:")
            assert url_line.endswith("/?token=" + TOKEN)
            url = url_line.split("=", 1)[1]
            authority = url.split("://", 1)[1].split("/", 1)[0]
            port = int(authority.rsplit(":", 1)[1])
            yield {
                "workspace": workspace,
                "library": library,
                "port": port,
                "token": TOKEN,
                "proc": proc,
                "stderr_lines": lines,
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


def request(port, method, path, body=None, token=None, host=None, raw_body=None):
    headers = {}
    if host is not None:
        headers["Host"] = host
    if token is not None:
        headers["X-Organon-Token"] = token
    data = None
    if raw_body is not None:
        data = raw_body
        headers["Content-Type"] = "application/json"
    elif body is not None:
        data = json.dumps(body).encode("utf-8")
        headers["Content-Type"] = "application/json"
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    try:
        connection.request(method, path, body=data, headers=headers)
        response = connection.getresponse()
        payload = response.read()
        return response.status, {key.lower(): value for key, value in response.getheaders()}, payload
    finally:
        connection.close()


def json_body(payload):
    return json.loads(payload.decode("utf-8"))


def test_static_assets_security_headers_auth_and_host_validation(ui_env):
    port = ui_env["port"]
    workspace = ui_env["workspace"]
    assert ui_env["proc"].poll() is None

    status, headers, payload = request(port, "GET", "/")
    assert status == 200
    assert headers["content-type"] == "text/html; charset=utf-8"
    assert headers["content-security-policy"] == CSP
    assert headers["x-content-type-options"] == "nosniff"
    assert headers["x-frame-options"] == "DENY"
    assert headers["cache-control"] == "no-store"
    assert headers["connection"] == "close"
    assert int(headers["content-length"]) == len(payload)
    assert b"<html" in payload.lower() or b"<!doctype" in payload.lower()

    status, headers, _ = request(port, "GET", "/index.html")
    assert status == 200
    assert headers["content-type"] == "text/html; charset=utf-8"
    status, headers, _ = request(port, "GET", "/app.js")
    assert status == 200
    assert headers["content-type"] == "application/javascript; charset=utf-8"
    assert headers["content-security-policy"] == CSP
    status, headers, _ = request(port, "GET", "/app.css")
    assert status == 200
    assert headers["content-type"] == "text/css; charset=utf-8"

    status, _, payload = request(port, "GET", "/no-such-asset")
    assert status == 404
    assert json_body(payload)["error"] == "not_found"

    # Token auth on /api/*.
    status, _, payload = request(port, "GET", "/api/state")
    assert status == 401
    assert json_body(payload)["error"] == "unauthorized"
    status, _, payload = request(port, "GET", "/api/state", token="f" * 64)
    assert status == 401
    assert json_body(payload) == {
        "error": "unauthorized",
        "message": "missing or invalid session token",
    }

    # Host validation (DNS rebinding defense) covers API and static routes.
    status, _, payload = request(port, "GET", "/api/state", token=TOKEN, host="evil.example")
    assert status == 403
    assert json_body(payload)["error"] == "forbidden_host"
    status, _, _ = request(port, "GET", "/", host="evil.example")
    assert status == 403
    status, _, _ = request(
        port, "GET", "/api/state", token=TOKEN, host=f"localhost.evil.example:{port}"
    )
    assert status == 403

    status, headers, payload = request(port, "GET", "/api/state", token=TOKEN)
    assert status == 200
    assert headers["content-type"] == "application/json; charset=utf-8"
    assert headers["content-security-policy"] == CSP
    state = json_body(payload)
    assert state["workspace_label"] == workspace.name
    assert state["library_label"] == "examples"
    assert isinstance(state["targets"], list)
    assert isinstance(state["collections"], list)

    # localhost Host and a query string are both accepted.
    status, _, payload = request(
        port, "GET", "/api/state?ui=1", token=TOKEN, host=f"localhost:{port}"
    )
    assert status == 200
    assert json_body(payload)["library_label"] == "examples"


def test_compat_and_export_endpoints_roundtrip(ui_env):
    port = ui_env["port"]
    workspace = ui_env["workspace"]
    library = ui_env["library"]

    compat = json_body(
        request(
            port,
            "POST",
            "/api/compat",
            body={"skills": ["plain-skill", "script-skill"]},
            token=TOKEN,
        )[2]
    )
    assert compat["skills"] == ["plain-skill", "script-skill"]
    assert compat["target_classes"] == {
        "local_harness": "full",
        "cloud_code_execution": "full",
        "chat_only": "partial",
    }
    assert compat["note"] == "Static capability analysis — does not measure model performance."
    assert any(
        entry["target_class"] == "chat_only" and entry["reason_code"] == "scripts_not_executable"
        for entry in compat["degradations"]
    )

    write(
        workspace / ".organon" / "collections.json",
        json.dumps(
            {
                "collections": [
                    {
                        "name": "Research",
                        "description": "demo",
                        "skills": ["plain-skill", "shell-skill"],
                    }
                ]
            }
        ),
    )
    status, _, payload = request(
        port, "POST", "/api/compat", body={"collection": "Research"}, token=TOKEN
    )
    assert status == 200
    collection_report = json_body(payload)
    assert collection_report["skills"] == ["plain-skill", "shell-skill"]
    assert collection_report["target_classes"]["cloud_code_execution"] == "partial"

    # skill_zip confirmation gate: preview writes nothing.
    out_preview = workspace / "api-out-preview"
    status, _, payload = request(
        port,
        "POST",
        "/api/export",
        body={
            "format": "skill_zip",
            "skills": ["shell-skill"],
            "out_dir": str(out_preview),
        },
        token=TOKEN,
    )
    assert status == 200
    preview = json_body(payload)
    assert preview["needs_confirmation"] is True
    assert preview["degradations"]
    assert not out_preview.exists()

    out_skill = workspace / "api-out-skill"
    status, _, payload = request(
        port,
        "POST",
        "/api/export",
        body={
            "format": "skill_zip",
            "skills": ["shell-skill"],
            "out_dir": str(out_skill),
            "allow_partial": True,
        },
        token=TOKEN,
    )
    assert status == 200
    exported = json_body(payload)
    assert exported["needs_confirmation"] is False
    assert exported["files"][0]["name"] == "shell-skill.zip"
    archive_path = Path(exported["files"][0]["path"])
    raw = archive_path.read_bytes()
    assert hashlib.sha256(raw).hexdigest() == exported["files"][0]["sha256"]
    with zipfile.ZipFile(archive_path) as archive:
        assert archive.testzip() is None
        assert archive.namelist() == [
            "shell-skill/LICENSE",
            "shell-skill/SKILL.md",
            "shell-skill/scripts/run.sh",
        ]
        assert archive.read("shell-skill/scripts/run.sh") == (
            library / "shell-skill" / "scripts" / "run.sh"
        ).read_bytes()

    # plugin_zip roundtrip.
    out_plugin = workspace / "api-out-plugin"
    status, _, payload = request(
        port,
        "POST",
        "/api/export",
        body={
            "format": "plugin_zip",
            "plugin_name": "web-bundle",
            "skills": ["plain-skill", "script-skill"],
            "out_dir": str(out_plugin),
        },
        token=TOKEN,
    )
    assert status == 200
    plugin = json_body(payload)
    assert plugin["needs_confirmation"] is False
    assert plugin["files"][0]["name"] == "web-bundle.zip"
    with zipfile.ZipFile(Path(plugin["files"][0]["path"])) as archive:
        assert archive.testzip() is None
        names = archive.namelist()
        assert names == sorted(names)
        assert ".claude-plugin/plugin.json" in names
        assert "skills/plain-skill/SKILL.md" in names
        manifest = json.loads(archive.read(".claude-plugin/plugin.json").decode("utf-8"))
        assert manifest["name"] == "web-bundle"
        assert manifest["displayName"] == "Web Bundle"
        assert manifest["license"] == "MIT"
        assert len(archive.read("README.md").decode("utf-8").split()) >= 40

    # marketplace roundtrip + managed re-export + unmanaged refusal.
    out_mp = workspace / "api-mp"
    status, _, payload = request(
        port,
        "POST",
        "/api/export",
        body={
            "format": "marketplace",
            "plugin_name": "web-bundle",
            "skills": ["plain-skill", "script-skill"],
            "out_dir": str(out_mp),
        },
        token=TOKEN,
    )
    assert status == 200
    marketplace = json_body(payload)
    assert marketplace["needs_confirmation"] is False
    target = Path(marketplace["directory"]).resolve()
    assert target == (out_mp / "organon-marketplace").resolve()
    manifest = json.loads((target / ".claude-plugin" / "marketplace.json").read_text(encoding="utf-8"))
    assert manifest == {
        "name": "web-bundle",
        "plugins": [{"name": "web-bundle", "source": "./plugins/web-bundle"}],
    }
    assert (target / "ORGANON_MARKETPLACE.json").is_file()
    status, _, payload = request(
        port,
        "POST",
        "/api/export",
        body={
            "format": "marketplace",
            "plugin_name": "web-bundle",
            "skills": ["plain-skill"],
            "out_dir": str(out_mp),
        },
        token=TOKEN,
    )
    assert status == 200
    assert json_body(payload)["needs_confirmation"] is False

    unmanaged = workspace / "api-mp-unmanaged" / "organon-marketplace"
    write(unmanaged / "user.txt", "keep me")
    status, _, payload = request(
        port,
        "POST",
        "/api/export",
        body={
            "format": "marketplace",
            "plugin_name": "web-bundle",
            "skills": ["plain-skill"],
            "out_dir": str(workspace / "api-mp-unmanaged"),
        },
        token=TOKEN,
    )
    assert status == 400
    error = json_body(payload)
    assert error["error"] == "invalid_input"
    assert "unmanaged non-empty directory" in error["message"]
    assert (unmanaged / "user.txt").read_text(encoding="utf-8") == "keep me"

    # markdown roundtrip with allow_partial.
    out_md = workspace / "api-md"
    status, _, payload = request(
        port,
        "POST",
        "/api/export",
        body={
            "format": "markdown",
            "skills": ["plain-skill", "shell-skill"],
            "out_dir": str(out_md),
            "allow_partial": True,
        },
        token=TOKEN,
    )
    assert status == 200
    markdown = json_body(payload)
    assert markdown["needs_confirmation"] is False
    assert [entry["name"] for entry in markdown["files"]] == [
        "organon-skill-bundle.md",
        "organon-skill-bundle.degradations.json",
    ]
    assert "## Skill: plain-skill" in (out_md / "organon-skill-bundle.md").read_text(encoding="utf-8")
    report = json.loads(
        (out_md / "organon-skill-bundle.degradations.json").read_text(encoding="utf-8")
    )
    assert any(entry["reason_code"] == "scripts_not_executable" for entry in report["degradations"])


def test_error_mapping_invalid_json_and_unknown_routes(ui_env):
    port = ui_env["port"]
    workspace = ui_env["workspace"]

    status, headers, payload = request(
        port, "POST", "/api/compat", raw_body=b"{not json", token=TOKEN
    )
    assert status == 400
    assert headers["content-type"] == "application/json; charset=utf-8"
    assert json_body(payload)["error"] == "invalid_json"

    status, _, payload = request(
        port, "POST", "/api/export", body={"format": "bogus"}, token=TOKEN
    )
    assert status == 400
    assert json_body(payload)["error"] == "invalid_input"

    status, _, payload = request(port, "POST", "/api/nope", body={}, token=TOKEN)
    assert status == 404
    assert json_body(payload)["error"] == "not_found"

    status, _, payload = request(port, "POST", "/api/undo", body={}, token=TOKEN)
    assert status == 400
    assert json_body(payload)["error"] == "invalid_input"
    assert "txn_id" in json_body(payload)["message"]

    status, _, payload = request(port, "DELETE", "/api/state", token=TOKEN)
    assert status == 405
    assert json_body(payload)["error"] == "method_not_allowed"

    (workspace / "not-a-repo").mkdir()
    status, _, payload = request(
        port,
        "POST",
        "/api/export/github",
        body={
            "repo_dir": str(workspace / "not-a-repo"),
            "skills": ["plain-skill"],
            "plugin_name": "x-bundle",
        },
        token=TOKEN,
    )
    assert status == 400
    error = json_body(payload)
    assert error["error"] == "invalid_input"
    assert "not a Git work tree" in error["message"]

    # Oversized declared body is rejected with 413 before any body is read.
    with socket.create_connection(("127.0.0.1", port), timeout=20) as sock:
        sock.sendall(
            (
                "POST /api/export HTTP/1.1\r\n"
                f"Host: 127.0.0.1:{port}\r\n"
                f"X-Organon-Token: {TOKEN}\r\n"
                "Content-Length: 9000000\r\n\r\n"
            ).encode("ascii")
        )
        chunks = []
        while True:
            chunk = sock.recv(65536)
            if not chunk:
                break
            chunks.append(chunk)
    reply = b"".join(chunks)
    assert reply.startswith(b"HTTP/1.1 413 ")
    assert b'"payload_too_large"' in reply


def test_export_github_roundtrip_subdir_and_dirty_guard(ui_env):
    git = shutil.which("git")
    if git is None:
        pytest.skip("git executable not available")
    port = ui_env["port"]
    workspace = ui_env["workspace"]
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

    payload = {
        "repo_dir": str(repo),
        "format": "codex",
        "plugin_name": "api-bundle",
        "skills": ["plain-skill"],
        "subdir": "team-tools",
    }
    status, _, body = request(port, "POST", "/api/export/github", body=payload, token=TOKEN)
    assert status == 200, body
    published = json_body(body)
    assert published["committed"] is True
    assert published["pushed"] is False
    assert published["status"] == "committed"
    assert len(published["commit_sha"]) == 40
    assert published["written"]
    assert all(path.startswith("team-tools/") for path in published["written"])
    assert "team-tools" in published["import_instructions"]
    manifest_path = repo / "team-tools" / ".agents" / "plugins" / "marketplace.json"
    assert manifest_path.is_file()
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    assert manifest == {
        "name": "api-bundle",
        "interface": {"displayName": "Api Bundle"},
        "plugins": [
            {
                "name": "api-bundle",
                "source": {"source": "local", "path": "./plugins/api-bundle"},
            }
        ],
    }
    assert (
        repo / "team-tools" / "plugins" / "api-bundle" / ".codex-plugin" / "plugin.json"
    ).is_file()
    assert git_cmd("log", "-1", "--pretty=%s").stdout.strip() == "Update skill marketplace via Organon"
    first_sha = published["commit_sha"]

    status, _, body = request(port, "POST", "/api/export/github", body=payload, token=TOKEN)
    assert status == 200
    repeated = json_body(body)
    assert repeated["status"] == "nothing_to_commit"
    assert repeated["committed"] is False
    assert repeated["pushed"] is False
    assert repeated["commit_sha"] == first_sha

    # Dirty repository is refused unless allow_dirty is explicit.
    write(repo / "wip.txt", "work in progress\n")
    status, _, body = request(port, "POST", "/api/export/github", body=payload, token=TOKEN)
    assert status == 400
    error = json_body(body)
    assert error["error"] == "invalid_input"
    assert "uncommitted changes" in error["message"]
    assert (repo / "wip.txt").is_file()
    assert git_cmd("rev-parse", "HEAD").stdout.strip() == first_sha

    dirty_payload = dict(payload, plugin_name="dirty-bundle", allow_dirty=True)
    status, _, body = request(port, "POST", "/api/export/github", body=dirty_payload, token=TOKEN)
    assert status == 200, body
    dirty_published = json_body(body)
    assert dirty_published["status"] == "committed"
    status_text = git_cmd("status", "--porcelain").stdout.strip()
    assert status_text == "?? wip.txt"
    committed_files = git_cmd("show", "--name-only", "--pretty=format:", "HEAD").stdout
    assert all(line.strip() != "wip.txt" for line in committed_files.splitlines())

    # push=true with no remote reports the clean git_push_failed error as HTTP 400.
    push_payload = dict(payload, plugin_name="push-bundle", allow_dirty=True, push=True)
    status, _, body = request(port, "POST", "/api/export/github", body=push_payload, token=TOKEN)
    assert status == 400
    error = json_body(body)
    assert error["error"] == "git_push_failed"
    assert str(repo) not in error["message"]


def test_cross_module_targets_collections_and_switch_roundtrip(ui_env):
    port = ui_env["port"]
    workspace = ui_env["workspace"]

    # 1. /api/targets/discover must not deadlock (regression for RwLock write->read nesting).
    status, _, body = request(port, "POST", "/api/targets/discover", body={}, token=TOKEN)
    assert status == 200, body
    assert isinstance(json_body(body)["targets"], list)

    # 2. Save custom target inside workspace (relative path resolved under workspace), never touches disk yet.
    status, _, body = request(
        port,
        "POST",
        "/api/targets",
        body={
            "id": "custom-local",
            "label": "Custom Local",
            "kind": "custom",
            "skills_dir": "sandbox-targets/custom/skills",
        },
        token=TOKEN,
    )
    assert status == 200, body
    state = json_body(body)
    custom = next(t for t in state["targets"] if t["id"] == "custom-local")
    target_skills = Path(custom["skills_dir"]).resolve()
    assert target_skills.is_relative_to(workspace.resolve())
    assert not target_skills.exists(), "save_target must not create or modify target dirs"

    # Invalid target id is rejected cleanly with HTTP 400 and does not mutate target list.
    status, _, body = request(
        port,
        "POST",
        "/api/targets",
        body={"id": "Bad ID With Spaces", "skills_dir": "sandbox-targets/bad"},
        token=TOKEN,
    )
    assert status == 400, body
    status, _, body = request(port, "GET", "/api/state", token=TOKEN)
    assert all(t["id"] != "Bad ID With Spaces" for t in json_body(body)["targets"])

    # 3. Collections save / list / delete.
    status, _, body = request(
        port,
        "POST",
        "/api/collections/save",
        body={"name": "Core Duo", "description": "Two skills", "skills": ["plain-skill"]},
        token=TOKEN,
    )
    assert status == 200, body
    cols = json_body(body)["collections"]
    assert any(c["name"] == "Core Duo" and c["skills"] == ["plain-skill"] for c in cols)
    status, _, body = request(
        port, "POST", "/api/collections/delete", body={"name": "Core Duo"}, token=TOKEN
    )
    assert status == 200, body
    assert all(c["name"] != "Core Duo" for c in json_body(body)["collections"])

    # 4. Create skill template via API.
    status, _, body = request(
        port,
        "POST",
        "/api/skills/create",
        body={
            "name": "fresh-skill",
            "description": "Created via HTTP API",
            "instructions": "Do one clean step.",
        },
        token=TOKEN,
    )
    assert status == 200, body
    assert (ui_env["library"] / "fresh-skill" / "SKILL.md").is_file()

    # 5. Matrix -> skill-detail -> plan -> apply -> stale 409 -> undo over HTTP.
    status, _, body = request(port, "GET", "/api/matrix", token=TOKEN)
    assert status == 200, body
    m = json_body(body)
    assert any(r["name"] == "fresh-skill" for r in m["matrix_rows"])

    status, _, body = request(
        port, "POST", "/api/skill-detail", body={"name": "script-skill"}, token=TOKEN
    )
    assert status == 200, body
    detail = json_body(body)
    assert detail["capabilities"]["has_scripts"] is True
    assert "compatibility" in detail and "targets" in detail

    sel = {"target_id": "custom-local", "skills": ["plain-skill"], "link_mode": "copy"}
    status, _, body = request(port, "POST", "/api/plan", body=sel, token=TOKEN)
    assert status == 200, body
    plan = json_body(body)
    assert len(plan["plan_id"]) == 64
    assert plan["summary"]["add"] == 1

    apply_body = {"selection": plan["selection"], "expected_plan_id": plan["plan_id"]}
    status, _, body = request(port, "POST", "/api/apply", body=apply_body, token=TOKEN)
    assert status == 200, body
    applied = json_body(body)
    assert (target_skills / "plain-skill" / "SKILL.md").is_file()
    assert applied["txn_id"]

    # Re-applying old plan after external modification must return 409 stale_plan and change nothing.
    external_text = "external edit\n"
    (target_skills / "plain-skill" / "SKILL.md").write_text(external_text, encoding="utf-8")
    status, _, body = request(port, "POST", "/api/apply", body=apply_body, token=TOKEN)
    assert status == 409, body
    assert json_body(body)["error"] == "stale_plan"
    assert (target_skills / "plain-skill" / "SKILL.md").read_text(encoding="utf-8") == external_text

    # Undo skips externally modified entry (never overwrites user edits) and reports it.
    status, _, body = request(
        port, "POST", "/api/undo", body={"txn_id": applied["txn_id"]}, token=TOKEN
    )
    assert status == 200, body
    undone = json_body(body)
    assert (target_skills / "plain-skill" / "SKILL.md").read_text(encoding="utf-8") == external_text
    assert isinstance(undone["skipped_external_changes"], list) and undone["skipped_external_changes"]

    # Next update moves the external-edit directory to backup losslessly; undo restores those exact bytes.
    status, _, body = request(port, "POST", "/api/plan", body=sel, token=TOKEN)
    assert status == 200, body
    plan2 = json_body(body)
    status, _, body = request(
        port,
        "POST",
        "/api/apply",
        body={"selection": plan2["selection"], "expected_plan_id": plan2["plan_id"]},
        token=TOKEN,
    )
    assert status == 200, body
    applied2 = json_body(body)
    status, _, body = request(
        port, "POST", "/api/undo", body={"txn_id": applied2["txn_id"]}, token=TOKEN
    )
    assert status == 200, body
    undone2 = json_body(body)
    assert undone2["undone"] is True
    assert (target_skills / "plain-skill" / "SKILL.md").read_text(encoding="utf-8") == external_text

    # Delete target config never deletes files on disk.
    status, _, body = request(
        port, "POST", "/api/targets/delete", body={"id": "custom-local"}, token=TOKEN
    )
    assert status == 200, body
    assert all(t["id"] != "custom-local" for t in json_body(body)["targets"])
    assert (target_skills / "plain-skill" / "SKILL.md").is_file()

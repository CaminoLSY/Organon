"""End-to-end tests for the local policy-gated Organon runtime CLI.

These tests drive the release binary through its batch ``runtime run``,
interactive ``runtime session`` and offline ``runtime-verify`` subcommands. They
need only the standard library and skip cleanly when the release binary has not
been built (set ``ORGANON_BIN`` or run ``cargo build --release``).
"""
import hashlib
import json
import os
import queue
import subprocess
import tempfile
import threading
import time
from pathlib import Path

import pytest

REPOSITORY = Path(__file__).resolve().parents[1]
TRACE_DOMAIN = b"organon.runtime.trace.v1"
POLICY_SCHEMA = "organon.runtime.policy.v1"
RUN_SCHEMA = "organon.runtime.run.v1"
VERIFY_SCHEMA = "organon.runtime.verify.v1"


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
        "organon release binary not built; run cargo build --release --manifest-path rust/Cargo.toml",
        allow_module_level=True,
    )


def canonical_json(value):
    """Compact sorted-key UTF-8 JSON, matching rust/src/receipt.rs."""
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False)


def canonical_sha256(value):
    return hashlib.sha256(canonical_json(value).encode("utf-8")).hexdigest()


def recompute_chain(trace):
    """Independent Python recomputation of the runtime hash chain."""
    chain = []
    previous = hashlib.sha256(TRACE_DOMAIN).digest()
    for entry in trace:
        previous = hashlib.sha256(previous + canonical_json(entry).encode("utf-8")).digest()
        chain.append(previous.hex())
    head = chain[-1] if chain else hashlib.sha256(TRACE_DOMAIN).hexdigest()
    return chain, head


def run_cli(*arguments, input_text=None):
    return subprocess.run(
        [str(BINARY), *map(str, arguments)],
        input=input_text,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=120,
        check=False,
    )


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return path


def make_workspace(root):
    (root / "data").mkdir(parents=True)
    (root / "notes").mkdir(parents=True)
    (root / "skills" / "demo").mkdir(parents=True)
    (root / "data" / "a.txt").write_bytes(b"alpha\n")
    (root / "data" / "b.txt").write_bytes(b"beta\n")
    (root / "data" / "left.csv").write_text("id,v\na,1\na,2\nb,3\n", encoding="utf-8")
    (root / "notes" / "readme.md").write_text("notes\n", encoding="utf-8")
    (root / "skills" / "demo" / "SKILL.md").write_text(
        "---\nname: demo\ndescription: Demo skill\n---\n\n# Demo\n", encoding="utf-8"
    )
    (root / "skills" / "demo" / "LICENSE").write_text("MIT\n", encoding="utf-8")


def full_policy(**overrides):
    policy = {
        "schema": POLICY_SCHEMA,
        "allowed_tools": [
            "eval-stats",
            "two-by-two",
            "table-probe",
            "skill-audit",
            "context-pack",
            "handoff-create",
            "resume",
        ],
        "max_steps": 32,
        "max_tool_calls": {"table-probe": 4},
        "allowed_path_prefixes": ["data", "notes", "skills"],
        "on_deny": "continue",
        "budget_bytes_max": 4096,
    }
    policy.update(overrides)
    return policy


def normalized_policy(policy):
    return {
        "schema": POLICY_SCHEMA,
        "allowed_tools": sorted(policy["allowed_tools"]),
        "max_steps": policy.get("max_steps", 32),
        "max_tool_calls": dict(sorted(policy.get("max_tool_calls", {}).items())),
        "allowed_path_prefixes": (
            sorted(policy["allowed_path_prefixes"]) if "allowed_path_prefixes" in policy else None
        ),
        "on_deny": policy.get("on_deny", "continue"),
        "budget_bytes_max": policy.get("budget_bytes_max"),
    }


class SessionClient:
    """Drive ``organon runtime session`` with portable threaded line reads."""

    def __init__(self, policy_path, root):
        self.process = subprocess.Popen(
            [str(BINARY), "runtime", "session", "--policy", str(policy_path), "--root", str(root)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        self.lines = queue.Queue()
        self.reader = threading.Thread(target=self._pump, daemon=True)
        self.reader.start()

    def _pump(self):
        for line in self.process.stdout:
            self.lines.put(line)
        self.lines.put(None)

    def send(self, value):
        self.process.stdin.write(json.dumps(value, ensure_ascii=False) + "\n")
        self.process.stdin.flush()

    def send_raw(self, text):
        self.process.stdin.write(text)
        self.process.stdin.flush()

    def read_response(self, timeout=15):
        try:
            line = self.lines.get(timeout=timeout)
        except queue.Empty:
            pytest.fail("timed out waiting for a runtime session response line")
        if line is None:
            pytest.fail("runtime session closed stdout before responding")
        return json.loads(line)

    def finish(self, timeout=15):
        self.process.stdin.close()
        returncode = self.process.wait(timeout=timeout)
        stderr = self.process.stderr.read()
        self.process.stdout.close()
        self.process.stderr.close()
        self.reader.join(timeout=5)
        return returncode, stderr

    def close(self):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait(timeout=10)
        for stream in (self.process.stdin, self.process.stdout, self.process.stderr):
            if stream is not None and not stream.closed:
                stream.close()


def test_batch_runtime_run_and_verify_roundtrip():
    with tempfile.TemporaryDirectory(prefix="organon-runtime-") as directory:
        base = Path(directory)
        root = base / "root"
        make_workspace(root)

        handoff_args = {
            "goal": "Runtime handoff",
            "verified_findings": [{"claim": "A is stable", "evidence": "data/a.txt"}],
            "artifacts": ["data/a.txt"],
            "next_actions": ["Verify on resume"],
        }
        created = run_cli(
            "handoff-create", "--root", root, "--input-json", json.dumps(handoff_args), "--json"
        )
        assert created.returncode == 0, created.stderr
        handoff_result = json.loads(created.stdout)["result"]

        policy = full_policy()
        plan = [
            {
                "tool": "context-pack",
                "arguments": {"files": ["data/a.txt", "notes/readme.md"], "budget_bytes": 128},
            },
            {"tool": "handoff-create", "arguments": handoff_args},
            {"tool": "resume", "arguments": {"handoff_json": handoff_result}},
            {"tool": "table-probe", "arguments": {"left": "data/left.csv", "left_key": ["id"]}},
            {"tool": "skill-audit", "arguments": {"skill_dir": "skills/demo"}},
            {"tool": "eval-stats", "arguments": {"mode": "reliability", "n": 10, "k": 1, "c": 6}},
            {"tool": "two-by-two", "arguments": {"mode": "event-counts", "total": 10, "a": 4, "b": 3}},
        ]
        policy_path = write_json(base / "policy.json", policy)
        plan_path = write_json(base / "plan.json", plan)
        run_path = base / "run.json"

        completed = run_cli(
            "runtime", "run", "--policy", policy_path, "--root", root, "--plan", plan_path, "--out", run_path
        )
        assert completed.returncode == 0, completed.stderr
        assert completed.stdout == ""
        raw_run = run_path.read_text(encoding="utf-8")
        assert raw_run.endswith("\n")
        envelope = json.loads(raw_run)
        assert envelope["tool"] == "runtime"
        assert envelope["engine"] == "organon-rust"
        assert envelope["version"] == "0.2.0"
        result = envelope["result"]
        assert result["schema"] == RUN_SCHEMA
        assert result["stop_reason"] == "plan_completed"
        assert result["proposed_steps"] == len(plan)
        assert result["steps_attempted"] == len(plan)
        assert result["allowed_steps"] == len(plan)
        assert result["denied_steps"] == 0
        assert result["tool_error_steps"] == 0
        assert len(result["trace"]) == len(plan)
        assert len(result["trace_chain_hex"]) == len(plan)
        for index, (entry, call) in enumerate(zip(result["trace"], plan)):
            assert entry["step"] == index
            assert entry["tool"] == call["tool"]
            assert entry["arguments_sha256"] == canonical_sha256(call["arguments"])
            assert entry["decision"] == "allow"
            assert entry["outcome"] == "ok"
            assert entry["reason_code"] is None
            assert len(entry["input_sha256"]) == 64
            assert len(entry["result_sha256"]) == 64

        expected_policy_sha = canonical_sha256(normalized_policy(policy))
        assert result["policy_sha256"] == expected_policy_sha
        expected_input_sha = canonical_sha256(
            {
                "tool": "runtime",
                "input": {
                    "policy": normalized_policy(policy),
                    "plan": [{"tool": call["tool"], "arguments": call["arguments"]} for call in plan],
                },
            }
        )
        assert envelope["receipt"]["input_sha256"] == expected_input_sha
        expected_result_sha = canonical_sha256(
            {
                "tool": "runtime",
                "engine": "organon-rust",
                "version": "0.2.0",
                "result": result,
            }
        )
        assert envelope["receipt"]["result_sha256"] == expected_result_sha

        chain, head = recompute_chain(result["trace"])
        assert chain == result["trace_chain_hex"]
        assert head == result["trace_head_sha256"]
        assert head == result["trace_chain_hex"][-1]
        assert str(base) not in raw_run
        assert str(root) not in raw_run

        # Offline verification accepts the file path, an inline result object,
        # a full envelope, and a pinned out-of-band expected head.
        verified = run_cli("runtime-verify", "--trace-json", run_path)
        assert verified.returncode == 0, verified.stderr
        verify_envelope = json.loads(verified.stdout)
        assert verify_envelope["tool"] == "runtime-verify"
        assert verify_envelope["result"] == {
            "schema": VERIFY_SCHEMA,
            "valid": True,
            "steps": len(plan),
            "trace_head_sha256": head,
        }
        assert verify_envelope["receipt"]["result_sha256"] == canonical_sha256(
            {
                "tool": "runtime-verify",
                "engine": "organon-rust",
                "version": "0.2.0",
                "result": verify_envelope["result"],
            }
        )
        for document in (result, envelope):
            inline = run_cli("runtime-verify", "--trace-json", json.dumps(document), "--expected-head", head)
            assert inline.returncode == 0, inline.stderr
            assert json.loads(inline.stdout)["result"]["valid"] is True
        alias = run_cli("runtime-verify", "--input-json", json.dumps(result))
        assert alias.returncode == 0, alias.stderr
        assert json.loads(alias.stdout)["result"]["steps"] == len(plan)
        wrong_head = run_cli("runtime-verify", "--trace-json", run_path, "--expected-head", "0" * 64)
        assert wrong_head.returncode == 2
        assert wrong_head.stdout == ""
        assert "trace_tampered" in wrong_head.stderr and "expected head" in wrong_head.stderr

        # Re-execution replays the plan in-process and proves file drift breaks
        # the recorded digests; restoring the bytes makes replay pass again.
        replay = run_cli(
            "runtime-verify",
            "--trace-json",
            run_path,
            "--re-execute",
            "--policy",
            policy_path,
            "--plan",
            plan_path,
            "--root",
            root,
        )
        assert replay.returncode == 0, replay.stderr
        assert json.loads(replay.stdout)["result"]["valid"] is True
        original = (root / "data" / "a.txt").read_bytes()
        (root / "data" / "a.txt").write_bytes(b"alpha changed\n")
        drifted = run_cli(
            "runtime-verify",
            "--trace-json",
            run_path,
            "--re-execute",
            "--policy",
            policy_path,
            "--plan",
            plan_path,
            "--root",
            root,
        )
        assert drifted.returncode == 2
        assert drifted.stdout == ""
        assert "replay_mismatch" in drifted.stderr and "mismatch_at_step: 0" in drifted.stderr
        (root / "data" / "a.txt").write_bytes(original)
        missing_flags = run_cli("runtime-verify", "--trace-json", run_path, "--re-execute")
        assert missing_flags.returncode == 2 and "--policy" in missing_flags.stderr
        # A combined trace document can carry policy and plan for replay.
        combined = dict(result, policy=policy, plan=plan)
        combined_replay = run_cli(
            "runtime-verify",
            "--trace-json",
            json.dumps(combined),
            "--re-execute",
            "--root",
            root,
        )
        assert combined_replay.returncode == 0, combined_replay.stderr
        assert json.loads(combined_replay.stdout)["result"]["valid"] is True

        # Identical inputs produce byte-identical output even after a delay.
        time.sleep(0.05)
        second = run_cli("runtime", "run", "--policy", policy_path, "--root", root, "--plan", plan_path)
        assert second.returncode == 0, second.stderr
        assert json.loads(second.stdout) == envelope
        assert str(base) not in second.stdout


def test_input_forms_and_strict_policy_validation():
    with tempfile.TemporaryDirectory(prefix="organon-runtime-policy-") as directory:
        base = Path(directory)
        root = base / "root"
        make_workspace(root)
        policy = full_policy(allowed_tools=["context-pack"], allowed_path_prefixes=["data"], max_steps=4)
        plan = [{"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 32}}]

        # Combined --input-json object and inline --policy-json / --plan-json.
        combined = run_cli(
            "runtime",
            "run",
            "--root",
            root,
            "--input-json",
            json.dumps({"policy": policy, "plan": plan}),
        )
        assert combined.returncode == 0, combined.stderr
        inline = run_cli(
            "runtime",
            "run",
            "--root",
            root,
            "--policy-json",
            json.dumps(policy),
            "--plan-json",
            json.dumps(plan),
        )
        assert inline.returncode == 0, inline.stderr
        assert json.loads(combined.stdout) == json.loads(inline.stdout)
        mixed = run_cli(
            "runtime",
            "run",
            "--root",
            root,
            "--input-json",
            json.dumps({"policy": policy, "plan": plan}),
            "--policy-json",
            json.dumps(policy),
        )
        assert mixed.returncode == 2 and "not both" in mixed.stderr
        extra_key = run_cli(
            "runtime",
            "run",
            "--root",
            root,
            "--input-json",
            json.dumps({"policy": policy, "plan": plan, "extra": 1}),
        )
        assert extra_key.returncode == 2 and "unknown field" in extra_key.stderr

        # Strict policy validation fails loudly on typos and bad values.
        invalid_policies = [
            {**policy, "allowed_tool": ["context-pack"]},
            {**policy, "max_steps": 0},
            {**policy, "max_steps": 1001},
            {**policy, "on_deny": "ignore"},
            {**policy, "allowed_path_prefixes": ["../data"]},
            {**policy, "allowed_path_prefixes": ["/data"]},
            {**policy, "allowed_path_prefixes": ["data/../out"]},
            {**policy, "max_tool_calls": {"shell": 1}},
            {**policy, "budget_bytes_max": 0},
            {"allowed_tools": ["context-pack"]},
            {"schema": "organon.runtime.policy.v2", "allowed_tools": ["context-pack"]},
        ]
        plan_path = write_json(base / "plan.json", plan)
        for invalid in invalid_policies:
            bad_policy_path = write_json(base / "bad-policy.json", invalid)
            completed = run_cli(
                "runtime", "run", "--policy", bad_policy_path, "--root", root, "--plan", plan_path
            )
            assert completed.returncode == 2, invalid
            assert completed.stdout == ""
            assert "invalid_input" in completed.stderr, completed.stderr
            assert "policy:" in completed.stderr, completed.stderr
        misspelled = run_cli(
            "runtime",
            "run",
            "--policy-json",
            json.dumps({**policy, "allowed_tool": ["context-pack"]}),
            "--root",
            root,
            "--plan-json",
            json.dumps(plan),
        )
        assert "unknown field 'allowed_tool'" in misspelled.stderr

        # Bad plan shapes are rejected before any tool runs.
        for bad_plan in ({"calls": []}, [1], [{"tool": 7}], [{"tool": "resume", "arguments": []}]):
            completed = run_cli(
                "runtime",
                "run",
                "--policy-json",
                json.dumps(policy),
                "--root",
                root,
                "--plan-json",
                json.dumps(bad_plan),
            )
            assert completed.returncode == 2
            assert "invalid_input" in completed.stderr
        # Session refuses --out and bad policies before entering the loop.
        session_out = run_cli(
            "runtime", "session", "--policy-json", json.dumps(policy), "--root", root, "--out", base / "x.json"
        )
        assert session_out.returncode == 2 and "--out" in session_out.stderr
        session_bad = run_cli(
            "runtime",
            "session",
            "--policy-json",
            json.dumps({**policy, "allowed_tool": []}),
            "--root",
            root,
        )
        assert session_bad.returncode == 2 and "unknown field" in session_bad.stderr


def test_denial_matrix_and_session_matches_batch_trace_head():
    with tempfile.TemporaryDirectory(prefix="organon-runtime-session-") as directory:
        base = Path(directory)
        root = base / "root"
        make_workspace(root)
        policy = full_policy(
            allowed_tools=["context-pack", "table-probe"],
            max_steps=16,
            max_tool_calls={"context-pack": 2, "table-probe": 1},
            allowed_path_prefixes=["data"],
            on_deny="continue",
            budget_bytes_max=64,
        )
        calls = [
            {"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 32}},
            {"tool": "resume", "arguments": {}},
            {"tool": "context-pack", "arguments": {"files": ["notes/readme.md"]}},
            {"tool": "context-pack", "arguments": {"files": ["../outside.txt"]}},
            {"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "root": "elsewhere"}},
            {"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 65}},
            {"tool": "context-pack", "arguments": {"files": ["data/b.txt"], "budget_bytes": 32}},
            {"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 32}},
            {"tool": "table-probe", "arguments": {"left": "data/missing.csv", "left_key": ["id"]}},
            {"tool": "table-probe", "arguments": {"left": "data/left.csv", "left_key": ["id"]}},
            {"tool": "context-pack", "arguments": {"files": ["data/../notes/readme.md"]}},
            {"tool": "shell", "arguments": {"cmd": "echo hi"}},
        ]
        expected_reasons = [
            None,
            "tool_not_allowed",
            "path_prefix_denied",
            "path_outside_root",
            "root_override_forbidden",
            "argument_budget_exceeded",
            None,
            "tool_call_budget_exceeded",
            "not_found",
            "tool_call_budget_exceeded",
            "path_prefix_denied",
            "tool_not_allowed",
        ]
        expected_decisions = [
            "allow",
            "deny",
            "deny",
            "deny",
            "deny",
            "deny",
            "allow",
            "deny",
            "allow",
            "deny",
            "deny",
            "deny",
        ]
        expected_outcomes = [
            "ok",
            "policy_denied",
            "policy_denied",
            "policy_denied",
            "policy_denied",
            "policy_denied",
            "ok",
            "policy_denied",
            "tool_error",
            "policy_denied",
            "policy_denied",
            "policy_denied",
        ]
        policy_path = write_json(base / "policy.json", policy)
        plan_path = write_json(base / "plan.json", calls)

        batch_completed = run_cli(
            "runtime", "run", "--policy", policy_path, "--root", root, "--plan", plan_path
        )
        assert batch_completed.returncode == 0, batch_completed.stderr
        assert str(base) not in batch_completed.stdout
        batch = json.loads(batch_completed.stdout)["result"]
        assert batch["stop_reason"] == "plan_completed"
        assert batch["proposed_steps"] == len(calls)
        assert batch["steps_attempted"] == len(calls)
        assert batch["allowed_steps"] == 3
        assert batch["denied_steps"] == 9
        assert batch["tool_error_steps"] == 1
        assert [entry["decision"] for entry in batch["trace"]] == expected_decisions
        assert [entry["outcome"] for entry in batch["trace"]] == expected_outcomes
        assert [entry["reason_code"] for entry in batch["trace"]] == expected_reasons
        assert batch["trace"][8]["input_sha256"] is None
        assert batch["trace"][8]["result_sha256"] is None
        assert batch["trace"][0]["tool"] == "context-pack"
        assert batch["trace"][1]["tool"] == "resume"
        assert batch["trace"][11]["tool"] == "shell"
        chain, head = recompute_chain(batch["trace"])
        assert chain == batch["trace_chain_hex"]
        assert head == batch["trace_head_sha256"]
        verified = run_cli("runtime-verify", "--trace-json", json.dumps(batch), "--expected-head", head)
        assert verified.returncode == 0, verified.stderr
        assert json.loads(verified.stdout)["result"]["steps"] == len(calls)

        # Interactive session over the exact same call sequence.
        client = SessionClient(policy_path, root)
        try:
            for index, call in enumerate(calls):
                if index == 1:
                    # Malformed lines are answered without touching the trace.
                    client.send_raw("{broken\n")
                    error = client.read_response()
                    assert error == {"error": "invalid_request", "done": False}
                    client.send({"command": "bogus"})
                    error = client.read_response()
                    assert error == {"error": "invalid_request", "done": False}
                client.send(call)
                response = client.read_response()
                assert response["step"] == index
                assert response["decision"] == expected_decisions[index]
                assert response["outcome"] == expected_outcomes[index]
                assert response["reason_code"] == expected_reasons[index]
                assert response["trace_head_sha256"] == batch["trace_chain_hex"][index]
                assert response["done"] is False
                assert response["stop_reason"] is None
                if expected_outcomes[index] == "ok":
                    assert response["result"]["tool"] in {"context-pack", "table-probe"}
                    assert response["result"]["receipt"]["result_sha256"] == batch["trace"][index]["result_sha256"]
                else:
                    assert response["result"] is None
            client.send({"command": "stop"})
            stop = client.read_response()
            assert stop["step"] == len(calls)
            assert stop["decision"] == "stop"
            assert stop["outcome"] == "stopped"
            assert stop["reason_code"] is None
            assert stop["result"] is None
            assert stop["done"] is True
            assert stop["stop_reason"] == "client_stop"
            assert stop["trace_head_sha256"] == batch["trace_head_sha256"]
            returncode, stderr = client.finish()
            assert returncode == 0
            assert "organon runtime session" in stderr
            assert str(base) not in stderr
        finally:
            client.close()


def test_session_stop_policy_budget_and_finished_errors():
    with tempfile.TemporaryDirectory(prefix="organon-runtime-stop-") as directory:
        base = Path(directory)
        root = base / "root"
        make_workspace(root)

        # on_deny=stop ends the session on the first denial.
        stop_policy = full_policy(
            allowed_tools=["resume"], allowed_path_prefixes=["data"], on_deny="stop", max_steps=4
        )
        client = SessionClient(write_json(base / "stop-policy.json", stop_policy), root)
        try:
            client.send({"tool": "context-pack", "arguments": {"files": ["data/a.txt"]}})
            denied = client.read_response()
            assert denied["step"] == 0
            assert denied["decision"] == "deny"
            assert denied["outcome"] == "policy_denied"
            assert denied["reason_code"] == "tool_not_allowed"
            assert denied["done"] is True
            assert denied["stop_reason"] == "denied_policy"
            assert len(denied["trace_head_sha256"]) == 64
            client.send({"tool": "resume", "arguments": {}})
            assert client.read_response() == {"error": "session_already_finished", "done": True}
            client.send({"command": "stop"})
            assert client.read_response() == {"error": "session_already_finished", "done": True}
            returncode, stderr = client.finish()
            assert returncode == 0, stderr
        finally:
            client.close()

        # Exhausting max_steps returns a stop response without appending an entry.
        budget_policy = full_policy(
            allowed_tools=["context-pack"], allowed_path_prefixes=["data"], max_steps=1
        )
        client = SessionClient(write_json(base / "budget-policy.json", budget_policy), root)
        try:
            client.send({"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 32}})
            first = client.read_response()
            assert first["step"] == 0 and first["done"] is False and first["outcome"] == "ok"
            client.send({"tool": "context-pack", "arguments": {"files": ["data/b.txt"], "budget_bytes": 32}})
            stopped = client.read_response()
            assert stopped["step"] == 1
            assert stopped["decision"] == "stop"
            assert stopped["outcome"] == "stopped"
            assert stopped["done"] is True
            assert stopped["stop_reason"] == "step_budget_exhausted"
            assert stopped["trace_head_sha256"] == first["trace_head_sha256"]
            client.send({"tool": "context-pack", "arguments": {"files": ["data/b.txt"], "budget_bytes": 32}})
            assert client.read_response() == {"error": "session_already_finished", "done": True}
            client.send({"command": "stop"})
            assert client.read_response() == {"error": "session_already_finished", "done": True}
            returncode, _stderr = client.finish()
            assert returncode == 0
        finally:
            client.close()

        # Clean EOF without an explicit stop exits 0 and answers every call line.
        policy_path = write_json(
            base / "eof-policy.json",
            full_policy(allowed_tools=["context-pack"], allowed_path_prefixes=["data"]),
        )
        completed = run_cli(
            "runtime",
            "session",
            "--policy",
            policy_path,
            "--root",
            root,
            input_text=json.dumps(
                {"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 32}}
            )
            + "\n",
        )
        assert completed.returncode == 0, completed.stderr
        lines = completed.stdout.splitlines()
        assert len(lines) == 1
        assert json.loads(lines[0])["outcome"] == "ok"


def test_verifier_rejects_tampering_and_anchors_rechained_fakes():
    with tempfile.TemporaryDirectory(prefix="organon-runtime-verify-") as directory:
        base = Path(directory)
        root = base / "root"
        make_workspace(root)
        policy = full_policy(allowed_tools=["context-pack"], allowed_path_prefixes=["data"])
        plan = [
            {"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 32}},
            {"tool": "resume", "arguments": {}},
        ]
        completed = run_cli(
            "runtime",
            "run",
            "--root",
            root,
            "--policy-json",
            json.dumps(policy),
            "--plan-json",
            json.dumps(plan),
        )
        assert completed.returncode == 0, completed.stderr
        envelope = json.loads(completed.stdout)
        result = envelope["result"]
        assert [entry["decision"] for entry in result["trace"]] == ["allow", "deny"]
        pinned_head = result["trace_head_sha256"]

        def verify(document, *extra):
            return run_cli("runtime-verify", "--trace-json", json.dumps(document), *extra)

        good = verify(result)
        assert good.returncode == 0, good.stderr

        # (a) One flipped result digest breaks the chain at that step.
        flipped = json.loads(json.dumps(result))
        original = flipped["trace"][0]["result_sha256"]
        flipped["trace"][0]["result_sha256"] = ("b" if original.startswith("a") else "a") + original[1:]
        tampered = verify(flipped)
        assert tampered.returncode == 2 and tampered.stdout == ""
        assert "trace_tampered" in tampered.stderr
        assert "mismatch_at_step: 0" in tampered.stderr

        # (b) Dropping the denial entry without re-chaining fails at the gap.
        dropped = json.loads(json.dumps(result))
        dropped["trace"] = dropped["trace"][:1]
        tampered = verify(dropped)
        assert tampered.returncode == 2
        assert "trace_tampered" in tampered.stderr and "mismatch_at_step: 1" in tampered.stderr

        # Swapped steps fail at step 0.
        swapped = json.loads(json.dumps(result))
        swapped["trace"] = list(reversed(swapped["trace"]))
        tampered = verify(swapped)
        assert tampered.returncode == 2
        assert "trace_tampered" in tampered.stderr and "mismatch_at_step: 0" in tampered.stderr

        # Inconsistent summary counts are rejected even when the chain is intact.
        counts = json.loads(json.dumps(result))
        counts["steps_attempted"] = 5
        tampered = verify(counts)
        assert tampered.returncode == 2
        assert "trace_tampered" in tampered.stderr and "summary_count_mismatch" in tampered.stderr

        # Minimal trace objects without summary fields still verify.
        minimal = {
            "trace": result["trace"],
            "trace_chain_hex": result["trace_chain_hex"],
            "trace_head_sha256": result["trace_head_sha256"],
        }
        assert verify(minimal).returncode == 0
        malformed = verify({"trace": [], "trace_chain_hex": [], "trace_head_sha256": 7})
        assert malformed.returncode == 2 and "trace_invalid" in malformed.stderr

        # Attacker rewrites the denial reason and recomputes chain + head.
        fake = json.loads(json.dumps(result))
        fake["trace"][1]["reason_code"] = "path_prefix_denied"
        fake_chain, fake_head = recompute_chain(fake["trace"])
        fake["trace_chain_hex"] = fake_chain
        fake["trace_head_sha256"] = fake_head
        assert fake_head != pinned_head

        # The re-chained trace is self-consistent without an anchor...
        self_consistent = verify(fake)
        assert self_consistent.returncode == 0, self_consistent.stderr
        assert json.loads(self_consistent.stdout)["result"]["valid"] is True
        # ...but the out-of-band pinned head catches the rewrite.
        anchored = verify(fake, "--expected-head", pinned_head)
        assert anchored.returncode == 2 and anchored.stdout == ""
        assert "trace_tampered" in anchored.stderr and "expected head" in anchored.stderr
        assert verify(fake, "--expected-head", fake_head).returncode == 0

        # Rebuilding the envelope receipt too still fails against the pinned head,
        # while the original envelope verifies with the pinned head.
        fake_envelope = json.loads(json.dumps(envelope))
        fake_envelope["result"] = fake
        fake_envelope["receipt"]["result_sha256"] = canonical_sha256(
            {
                "tool": fake_envelope["tool"],
                "engine": fake_envelope["engine"],
                "version": fake_envelope["version"],
                "result": fake,
            }
        )
        assert verify(fake_envelope).returncode == 0
        anchored_env = verify(fake_envelope, "--expected-head", pinned_head)
        assert anchored_env.returncode == 2 and "expected head" in anchored_env.stderr
        assert verify(envelope, "--expected-head", pinned_head).returncode == 0
        # A stale envelope receipt around a modified result is rejected outright.
        stale = json.loads(json.dumps(envelope))
        stale["result"]["stop_reason"] = "denied_policy"
        stale_check = verify(stale)
        assert stale_check.returncode == 2 and "trace_tampered" in stale_check.stderr
        # Malformed expected head is a usage error.
        malformed_head = run_cli(
            "runtime-verify", "--trace-json", json.dumps(result), "--expected-head", "not-hex"
        )
        assert malformed_head.returncode == 2 and "invalid_input" in malformed_head.stderr


def test_trace_chain_matches_python_hashlib_including_unicode():
    with tempfile.TemporaryDirectory(prefix="organon-runtime-chain-") as directory:
        base = Path(directory)
        root = base / "root"
        make_workspace(root)
        policy = full_policy(allowed_tools=["context-pack"], allowed_path_prefixes=["data"])
        plan = [
            {"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 16}},
            {"tool": "未知工具", "arguments": {"x": "世界"}},
        ]
        completed = run_cli(
            "runtime",
            "run",
            "--root",
            root,
            "--policy-json",
            json.dumps(policy, ensure_ascii=False),
            "--plan-json",
            json.dumps(plan, ensure_ascii=False),
        )
        assert completed.returncode == 0, completed.stderr
        result = json.loads(completed.stdout)["result"]
        assert result["trace"][1]["tool"] == "未知工具"
        assert result["trace"][1]["reason_code"] == "tool_not_allowed"
        assert canonical_json({"x": "世界"}) == '{"x":"世界"}'
        for entry, call in zip(result["trace"], plan):
            assert entry["arguments_sha256"] == canonical_sha256(call["arguments"])
        anchor = hashlib.sha256(TRACE_DOMAIN).hexdigest()
        assert len(anchor) == 64
        first = hashlib.sha256(
            hashlib.sha256(TRACE_DOMAIN).digest() + canonical_json(result["trace"][0]).encode("utf-8")
        ).hexdigest()
        assert result["trace_chain_hex"][0] == first
        chain, head = recompute_chain(result["trace"])
        assert chain == result["trace_chain_hex"]
        assert head == result["trace_head_sha256"]
        assert head != anchor
        verified = run_cli("runtime-verify", "--trace-json", json.dumps(result), "--expected-head", head)
        assert verified.returncode == 0, verified.stderr
        assert json.loads(verified.stdout)["result"]["trace_head_sha256"] == head

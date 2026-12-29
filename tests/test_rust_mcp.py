"""End-to-end tests for the native Organon MCP server and CLI.

These tests use the official Python ``mcp`` SDK as a real stdio client and
compare every tool against the pure-Python reference scripts shipped in
``examples/sample-alpha/scripts``. They skip cleanly when the optional
``mcp`` package is not installed or when the Rust release binary has not been
built (set ORGANON_BIN or run ``cargo build --release --manifest-path
rust/Cargo.toml``).
"""
import asyncio
import hashlib
import importlib.util
import json
import math
import os
import random
import shutil
import subprocess
import sys
import tempfile
from fractions import Fraction
from pathlib import Path

import pytest

pytest.importorskip("mcp")

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

REPOSITORY = Path(__file__).resolve().parents[1]
SKILLS = REPOSITORY / "examples"
PUBLISHED_SKILLS = sorted(path.name for path in SKILLS.iterdir() if path.is_dir())

DRIVE_PATH = "C" + ":/Windows/win.ini"

EXPECTED_TOOLS = {
    "organon_eval_stats",
    "organon_two_by_two",
    "organon_table_probe",
    "organon_skill_audit",
    "organon_context_pack",
    "organon_handoff_create",
    "organon_resume",
    "organon_search_skills",
    "organon_get_skill",
    "organon_hub_matrix",
}
# Read-only hub/skill-library tools whose schemas allow empty objects or optional-only arguments.
HUB_LIBRARY_TOOLS = {"organon_search_skills", "organon_get_skill", "organon_hub_matrix"}
CHECK_NAMES = {
    "skill_md_present",
    "frontmatter_present",
    "name_format_valid",
    "name_matches_directory",
    "description_present",
    "license_present",
    "top_level_entries_allowed",
    "links_resolved",
    "no_symlink_entries",
}


def load_script(relative):
    path = REPOSITORY / "tests" / "oracle" / relative
    spec = importlib.util.spec_from_file_location(path.stem, path)
    module = importlib.util.module_from_spec(spec)
    previous = sys.dont_write_bytecode
    sys.dont_write_bytecode = True
    try:
        spec.loader.exec_module(module)
    finally:
        sys.dont_write_bytecode = previous
    return module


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

STATS = load_script("eval_stats.py")
TWO_BY_TWO = load_script("two_by_two.py")
TABLE_PROBE = load_script("table_probe.py")


def server_environment():
    keep = {
        "PATH",
        "SYSTEMROOT",
        "WINDIR",
        "TEMP",
        "TMP",
        "HOME",
        "USERPROFILE",
        "LANG",
        "LC_ALL",
        "COMSPEC",
    }
    env = {key: value for key, value in os.environ.items() if key.upper() in keep}
    env.setdefault("PATH", os.defpath)
    return env


def run_session(root, callback):
    """Run one MCP client session against ``organon mcp --root <root>``."""

    async def runner():
        params = StdioServerParameters(
            command=str(BINARY),
            args=["mcp", "--root", str(root)],
            env=server_environment(),
        )
        async with (
            stdio_client(params) as (read_stream, write_stream),
            ClientSession(read_stream, write_stream) as session,
        ):
            init = await session.initialize()
            return await callback(session, init)

    return asyncio.run(runner())


def run_cli(*arguments):
    return subprocess.run(
        [str(BINARY), *map(str, arguments)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=120,
        check=False,
    )


def assert_value_close(actual, expected, path="result"):
    """Compare JSON against a Python oracle value; floats use a tight tolerance."""
    if expected is None or isinstance(expected, (bool, str)):
        assert actual == expected and type(actual) is type(expected), f"{path}: {actual!r} != {expected!r}"
    elif isinstance(expected, int):
        assert isinstance(actual, int) and not isinstance(actual, bool), f"{path}: {actual!r} not int"
        assert actual == expected, f"{path}: {actual!r} != {expected!r}"
    elif isinstance(expected, float):
        assert isinstance(actual, (int, float)) and not isinstance(actual, bool), f"{path}: {actual!r}"
        assert math.isclose(actual, expected, rel_tol=1e-12, abs_tol=1e-15), (
            f"{path}: {actual!r} != {expected!r}"
        )
    elif isinstance(expected, dict):
        assert isinstance(actual, dict), f"{path}: {type(actual)} not dict"
        assert set(actual) == set(expected), f"{path}: keys differ {set(actual) ^ set(expected)}"
        for key in expected:
            assert_value_close(actual[key], expected[key], f"{path}.{key}")
    elif isinstance(expected, list):
        assert isinstance(actual, list) and len(actual) == len(expected), f"{path}: list length"
        for index, (actual_item, expected_item) in enumerate(zip(actual, expected)):
            assert_value_close(actual_item, expected_item, f"{path}[{index}]")
    else:  # pragma: no cover - guard against new oracle types
        raise AssertionError(f"unsupported expected type at {path}: {type(expected)}")


def assert_receipt(envelope, tool):
    assert envelope["tool"] == tool
    assert envelope["engine"] == "organon-rust"
    assert envelope["version"] == "0.3.0"
    for key in ("input_sha256", "result_sha256"):
        digest = envelope["receipt"][key]
        assert isinstance(digest, str) and len(digest) == 64
        assert all(character in "0123456789abcdef" for character in digest)


def canonical_json(value):
    """Compact sorted-key UTF-8 JSON, matching ``rust/src/receipt.rs``."""
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False)


def canonical_sha256(value):
    return hashlib.sha256(canonical_json(value).encode("utf-8")).hexdigest()


def sha256_bytes(data):
    return hashlib.sha256(data).hexdigest()


async def call_envelope(session, name, arguments):
    result = await session.call_tool(name, arguments)
    assert result.is_error is False, [getattr(item, "text", None) for item in result.content]
    assert result.content and result.content[0].type == "text"
    return json.loads(result.content[0].text)


async def call_error(session, name, arguments):
    result = await session.call_tool(name, arguments)
    assert result.is_error is True, f"expected tool error, got {result.content!r}"
    body = json.loads(result.content[0].text)
    assert set(body["error"]) == {"code", "message"}
    return body["error"]


async def reliability_call(session, n, k, c, alpha=0.05):
    arguments = {"mode": "reliability", "n": n, "k": k, "c": c, "alpha": alpha}
    return await call_envelope(session, "organon_eval_stats", arguments)


def test_initialize_list_tools_and_ping():
    with tempfile.TemporaryDirectory(prefix="organon-mcp-") as directory:

        async def body(session, init):
            assert init.protocol_version in {"2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"}
            assert init.server_info.name == "organon-mcp"
            assert init.server_info.version == "0.3.0"
            assert init.capabilities.tools is not None
            assert init.capabilities.tools.list_changed is False

            listed = await session.list_tools()
            tools = {tool.name: tool for tool in listed.tools}
            assert set(tools) == EXPECTED_TOOLS
            for name, tool in tools.items():
                schema = tool.input_schema
                assert schema["type"] == "object", name
                assert schema["additionalProperties"] is False, name
                assert isinstance(schema["properties"], dict), name
                assert isinstance(schema["required"], list), name
                if name in HUB_LIBRARY_TOOLS:
                    assert name in EXPECTED_TOOLS, name
                else:
                    assert schema["properties"], name
                    assert schema["required"], name
                for required in schema["required"]:
                    assert required in schema["properties"], (name, required)
                assert tool.description and len(tool.description) > 30, name
            assert len(tools) == 10
            assert "mode" in tools["organon_eval_stats"].input_schema["properties"]
            assert "mode" in tools["organon_two_by_two"].input_schema["properties"]
            assert tools["organon_table_probe"].input_schema["required"] == ["left"]
            assert tools["organon_skill_audit"].input_schema["required"] == ["skill_dir"]
            assert tools["organon_context_pack"].input_schema["required"] == ["files"]
            assert set(tools["organon_context_pack"].input_schema["properties"]) == {"files", "budget_bytes"}
            budget_schema = tools["organon_context_pack"].input_schema["properties"]["budget_bytes"]
            assert budget_schema["minimum"] == 1
            assert budget_schema["maximum"] == 16777216
            assert tools["organon_handoff_create"].input_schema["required"] == ["goal"]
            findings_schema = tools["organon_handoff_create"].input_schema["properties"]["verified_findings"]
            assert findings_schema["items"]["required"] == ["claim", "evidence"]
            assert findings_schema["items"]["additionalProperties"] is False
            assert tools["organon_resume"].input_schema["required"] == ["handoff_json"]
            assert set(tools["organon_resume"].input_schema["properties"]) == {"handoff_json"}
            assert tools["organon_search_skills"].input_schema["required"] == []
            assert set(tools["organon_search_skills"].input_schema["properties"]) == {"query", "limit"}
            limit_schema = tools["organon_search_skills"].input_schema["properties"]["limit"]
            assert limit_schema["minimum"] == 1 and limit_schema["maximum"] == 50
            assert tools["organon_get_skill"].input_schema["required"] == ["name"]
            assert set(tools["organon_get_skill"].input_schema["properties"]) == {"name", "max_bytes"}
            assert tools["organon_hub_matrix"].input_schema["required"] == []
            assert tools["organon_hub_matrix"].input_schema["properties"] == {}
            for name in HUB_LIBRARY_TOOLS:
                assert "Read-only" in tools[name].description, name

            pong = await session.send_ping()
            assert pong is not None

        run_session(directory, body)


def test_reliability_matches_python_oracle_and_cli_receipts():
    cases = [
        (10, 6, 1, 0.05),
        (10, 6, 3, 0.05),
        (10, 6, 1, 0.01),
        (100, 40, 5, 0.1),
        (5, 0, 2, 0.05),
        (7, 7, 4, 0.01),
        (20, 13, 8, 0.05),
        (40, 17, 12, 0.001),
        (1, 1, 1, 0.5),
        (12, 3, 11, 0.05),
    ]
    with tempfile.TemporaryDirectory(prefix="organon-mcp-") as directory:

        async def body(session, _init):
            for n, c, k, alpha in cases:
                envelope = await reliability_call(session, n, k, c, alpha)
                assert_receipt(envelope, "eval-stats.reliability")
                expected = STATS.reliability(n, c, k, alpha=alpha)
                assert_value_close(envelope["result"], expected)

                repeated = await reliability_call(session, n, k, c, alpha)
                assert repeated == envelope, "identical input must yield an identical receipt"

                # CLI and MCP share canonical inputs, so receipts match byte for byte.
                completed = run_cli(
                    "eval-stats", "reliability", "--n", n, "--k", k, "--c", c, "--alpha", alpha, "--json"
                )
                assert completed.returncode == 0, completed.stderr
                cli_envelope = json.loads(completed.stdout)
                assert cli_envelope["receipt"] == envelope["receipt"]
                assert_value_close(cli_envelope["result"], expected)

            # Exact-fraction anchors from the reference oracle tests.
            anchor = await reliability_call(session, 10, 1, 6)
            assert anchor["result"]["pass_at_k_unbiased"]["exact"] == "3/5"
            triple = await reliability_call(session, 10, 3, 6)
            assert triple["result"]["pass_at_k_unbiased"]["exact"] == "29/30"
            assert_value_close(triple["result"]["pass_pow_k_iid"], 0.216)

            # Batch mode reuses the same per-case results and canonical inputs.
            batch = await call_envelope(
                session,
                "organon_eval_stats",
                {
                    "mode": "reliability",
                    "cases": [
                        {"n": 10, "k": 1, "c": 6},
                        {"n": 10, "k": 3, "c": 6, "alpha": 0.1},
                        {"trials": 20, "successes": 13, "k": 8},
                    ],
                },
            )
            assert_receipt(batch, "eval-stats.reliability")
            assert batch["result"]["count"] == 3
            expected_cases = [
                STATS.reliability(10, 6, 1),
                STATS.reliability(10, 6, 3, alpha=0.1),
                STATS.reliability(20, 13, 8),
            ]
            for actual, expected in zip(batch["result"]["results"], expected_cases):
                assert_value_close(actual, expected)

            # Invalid inputs become tool errors, not protocol failures.
            error = await call_error(
                session,
                "organon_eval_stats",
                {"mode": "reliability", "n": 10, "k": 1, "c": 11},
            )
            assert error["code"] == "invalid_input"

        run_session(directory, body)


def test_multiplicity_and_evalues_match_python_oracle():
    pvalue_sets = [
        [0.01, 0.04, 0.03],
        [0.001, 0.2, 0.05, 0.049, 0.9],
        [0.5],
        [0.02, 0.02, 0.02, 0.02],
        [0.0, 1.0, 0.5, 0.25, 0.049],
    ]
    evalue_cases = [
        (["2.0", "10.0"], "0.05"),
        (["0.5", "0.25", "1.5"], "0.1"),
        (["1e400"], "0.05"),
        (["1e-400", "1e-400"], "0.05"),
        (["3", "7"], "0.1"),
        (["2.5", "2.5", "2.5"], "0.05"),
    ]
    with tempfile.TemporaryDirectory(prefix="organon-mcp-") as directory:

        async def body(session, _init):
            for pvalues in pvalue_sets:
                envelope = await call_envelope(
                    session, "organon_eval_stats", {"mode": "multiplicity", "pvalues": pvalues}
                )
                assert_receipt(envelope, "eval-stats.multiplicity")
                expected = STATS.multiplicity(pvalues)
                assert_value_close(envelope["result"], expected)
                for item in envelope["result"]["results"]:
                    assert isinstance(item["reject_holm"], bool)
                    assert isinstance(item["reject_bh"], bool)

            reference = await call_envelope(
                session,
                "organon_eval_stats",
                {"mode": "multiplicity", "pvalues": [0.01, 0.04, 0.03], "alpha": 0.05},
            )
            flags = [item["reject_holm"] for item in reference["result"]["results"]]
            bh_flags = [item["reject_bh"] for item in reference["result"]["results"]]
            assert flags == [True, False, False]
            assert bh_flags == [True, True, True]
            completed = run_cli("eval-stats", "multiplicity", "--pvalues", "0.01,0.04,0.03")
            assert completed.returncode == 0, completed.stderr
            assert json.loads(completed.stdout)["receipt"] == reference["receipt"]

            for evalues, alpha in evalue_cases:
                envelope = await call_envelope(
                    session,
                    "organon_eval_stats",
                    {"mode": "evalue-combine", "evalues": evalues, "alpha": alpha},
                )
                assert_receipt(envelope, "eval-stats.evalue-combine")
                expected = STATS.evalue_combine(evalues, alpha=alpha)
                assert envelope["result"] == expected, (evalues, envelope["result"], expected)

            reference = await call_envelope(
                session,
                "organon_eval_stats",
                {"mode": "evalue-combine", "evalues": ["2.0", "10.0"], "alpha": 0.05},
            )
            product = reference["result"]["sequential_or_independent_product"]
            assert product["e_product"] == 20.0 and product["reject"] is True
            completed = run_cli("eval-stats", "evalue-combine", "--evalues", "2.0,10.0")
            assert completed.returncode == 0, completed.stderr
            assert json.loads(completed.stdout)["receipt"] == reference["receipt"]

            error = await call_error(
                session, "organon_eval_stats", {"mode": "evalue-combine", "evalues": ["-1"]}
            )
            assert error["code"] == "invalid_input"

        run_session(directory, body)


def test_two_by_two_event_counts_differential_random():
    rng = random.Random(20261229)
    with tempfile.TemporaryDirectory(prefix="organon-mcp-") as directory:

        async def body(session, _init):
            # 50 random valid `either` triples: Rust result must equal the Python dict.
            for _ in range(50):
                total = rng.randint(0, 40)
                a = rng.randint(0, total)
                b = rng.randint(0, total)
                either = rng.randint(max(a, b), min(total, a + b))
                envelope = await call_envelope(
                    session,
                    "organon_two_by_two",
                    {"mode": "event-counts", "total": total, "a": a, "b": b, "either": either},
                )
                assert_receipt(envelope, "two-by-two.event-counts")
                expected = TWO_BY_TWO.event_counts(total, a, b, either=either)
                assert envelope["result"] == expected, (total, a, b, either)

            # 30 random discordant triples built from an attainable overlap.
            for _ in range(30):
                total = rng.randint(0, 40)
                a = rng.randint(0, total)
                b = rng.randint(0, total)
                low, high = max(0, a + b - total), min(a, b)
                overlap = rng.randint(low, high)
                discordant = a + b - 2 * overlap
                if rng.random() < 0.5:
                    arguments = {
                        "mode": "event-counts",
                        "total": total,
                        "a": a,
                        "b": b,
                        "either": a + b - overlap,
                        "discordant": discordant,
                    }
                    expected = TWO_BY_TWO.event_counts(
                        total, a, b, either=a + b - overlap, discordant=discordant
                    )
                else:
                    arguments = {
                        "mode": "event-counts",
                        "total": total,
                        "a": a,
                        "b": b,
                        "discordant": discordant,
                    }
                    expected = TWO_BY_TWO.event_counts(total, a, b, discordant=discordant)
                envelope = await call_envelope(session, "organon_two_by_two", arguments)
                assert envelope["result"] == expected, arguments

            # Invalid inputs: Python raises ValueError, Rust returns a tool error.
            invalid_cases = [
                {"total": 10, "a": 8, "b": 8, "either": 15},
                {"total": 10, "a": 3, "b": 4, "discordant": 2},
                {"total": 10, "a": 4, "b": 5, "either": 6, "discordant": 5},
                {"total": 10, "a": 11, "b": 0},
                {"total": -1, "a": 0, "b": 0},
            ]
            for arguments in invalid_cases:
                with pytest.raises(ValueError):
                    TWO_BY_TWO.event_counts(
                        arguments["total"],
                        arguments["a"],
                        arguments["b"],
                        either=arguments.get("either"),
                        discordant=arguments.get("discordant"),
                    )
                error = await call_error(session, "organon_two_by_two", {"mode": "event-counts", **arguments})
                assert error["code"] == "invalid_input", arguments

            anchor = await call_envelope(
                session,
                "organon_two_by_two",
                {"mode": "event-counts", "total": 100, "a": 40, "b": 30},
            )
            assert anchor["result"]["both_range"] == [0, 30]
            observed = await call_envelope(
                session,
                "organon_two_by_two",
                {"mode": "event-counts", "total": 100, "a": 40, "b": 30, "either": 55},
            )
            assert observed["result"]["both_range"] == [15, 15]

        run_session(directory, body)


def test_two_by_two_crossed_effects_differential_random():
    rng = random.Random(20261230)
    pool = ["0", "1", "1/2", "-1/4", "3/4", "0.1", "2.5", "1/3", "7", "-3/2", "0.25", "10/3"]
    with tempfile.TemporaryDirectory(prefix="organon-mcp-") as directory:

        async def body(session, _init):
            for _ in range(30):
                tokens = []
                while len(tokens) < 4:
                    if rng.random() < 0.22:
                        tokens.append(None)
                    else:
                        tokens.append(rng.choice(pool))
                if all(token is None for token in tokens):
                    tokens[rng.randrange(4)] = "1/2"
                python_cells = [None if token is None else Fraction(token) for token in tokens]
                expected = TWO_BY_TWO.crossed_effects(tuple(python_cells[:2]), tuple(python_cells[2:]))
                expected = json.loads(json.dumps(expected, default=TWO_BY_TWO.exact_json))
                # Missing cells may be spelled as JSON null or as the "?" token.
                json_cells = [
                    ("?" if rng.random() < 0.5 else None) if token is None else token for token in tokens
                ]
                envelope = await call_envelope(
                    session,
                    "organon_two_by_two",
                    {
                        "mode": "crossed-effects",
                        "first": json_cells[:2],
                        "second": json_cells[2:],
                    },
                )
                assert_receipt(envelope, "two-by-two.crossed-effects")
                assert envelope["result"] == expected, (tokens, json_cells)

            anchor = await call_envelope(
                session,
                "organon_two_by_two",
                {"mode": "crossed-effects", "first": ["1/2", "3/4"], "second": ["1/2", "1"]},
            )
            result = anchor["result"]
            assert result["changed_minus_baseline_at_fixed_level"]["first"] == "1/4"
            assert result["changed_minus_baseline_at_fixed_level"]["second"] == "1/2"
            assert result["second_minus_first_within_arm"]["baseline"] == 0
            assert result["additive_interaction"] == "1/4"

            # CLI flags and MCP arguments produce the same receipt; decimals normalise.
            completed = run_cli(
                "two-by-two", "crossed-effects", "--first", "1/2,3/4", "--second", "1/2,1", "--json"
            )
            assert completed.returncode == 0, completed.stderr
            cli_envelope = json.loads(completed.stdout)
            assert cli_envelope["receipt"] == anchor["receipt"]
            decimal = await call_envelope(
                session,
                "organon_two_by_two",
                {"mode": "crossed-effects", "first": [0.5, 0.75], "second": ["0.5", 1]},
            )
            assert decimal["receipt"] == anchor["receipt"]

            # Missing cells propagate as null; all-missing is a tool error.
            partial = await call_envelope(
                session,
                "organon_two_by_two",
                {"mode": "crossed-effects", "first": ["1/2", None], "second": ["1/2", "1"]},
            )
            assert partial["result"]["changed_minus_baseline_at_fixed_level"]["first"] is None
            assert partial["result"]["changed_second_minus_baseline_first"] == "1/2"
            error = await call_error(
                session,
                "organon_two_by_two",
                {"mode": "crossed-effects", "first": [None, None], "second": [None, None]},
            )
            assert error["code"] == "invalid_input"

        run_session(directory, body)


def python_table_probe(
    left_path,
    keys,
    *,
    right_path=None,
    right_key=None,
    missing=(),
    column_missing=(),
    right_column_missing=(),
    time_field=None,
    delimiter=None,
):
    settings = {
        "missing": list(missing),
        "delimiter": {"tab": "\t", "comma": ","}.get(delimiter),
        "encoding": "utf-8-sig",
    }
    left, left_keys = TABLE_PROBE.read_table(
        Path(left_path), keys=keys, column_missing=list(column_missing), time_field=time_field, **settings
    )
    result = {"left": left}
    if right_path is not None:
        right, right_keys = TABLE_PROBE.read_table(
            Path(right_path),
            keys=list(right_key if right_key is not None else keys),
            column_missing=list(right_column_missing),
            **settings,
        )
        result.update(right=right, join=TABLE_PROBE.join_counts(left, left_keys, right, right_keys))
    return result


def test_table_probe_matches_python_oracle_and_enforces_sandbox():
    with tempfile.TemporaryDirectory(prefix="organon-mcp-") as directory:
        base = Path(directory)
        root = base / "root"
        (root / "data").mkdir(parents=True)
        (root / "data" / "left.csv").write_text(
            "id,batch,score,when\na,1,10,2024-01-02T03:04:05Z\n"
            "a,1,NA,2024-01-01T10:00:00\n"
            "b,2,,2024-03-01T00:30:00+08:00\n"
            "c,3,7,not-a-date\n"
            "d,4,8,2024-02-29T23:59:59.5Z\n",
            encoding="utf-8",
        )
        (root / "data" / "right.csv").write_text(
            "code,label\na,x\na,y\nb,z\ne,w\n,\n", encoding="utf-8"
        )
        (root / "extra.tsv").write_text("id\tvalue\na\t1\na\t2\nb\t3\n", encoding="utf-8")
        (base / "outside.csv").write_text("id,value\nsecret,1\n", encoding="utf-8")
        outside_absolute = str(base / "outside.csv")

        async def valid_body(session, _init):
            # Valid join with matching column names, shared missing markers.
            (root / "right_valid.csv").write_text("id,label\na,x\na,y\nb,z\ne,w\n", encoding="utf-8")
            arguments = {
                "left": "data/left.csv",
                "left_key": ["id"],
                "right": "right_valid.csv",
                "right_key": ["id"],
                "missing": ["NA"],
            }
            envelope = await call_envelope(session, "organon_table_probe", arguments)
            assert_receipt(envelope, "table-probe")
            expected = python_table_probe(
                root / "data" / "left.csv",
                ["id"],
                right_path=root / "right_valid.csv",
                right_key=["id"],
                missing=["NA"],
            )
            assert_value_close(envelope["result"], expected)
            # Python canonical JSON reproduces the Rust result_sha256 receipt exactly.
            assert canonical_sha256(
                {
                    "tool": envelope["tool"],
                    "engine": envelope["engine"],
                    "version": envelope["version"],
                    "result": expected,
                }
            ) == envelope["receipt"]["result_sha256"]

            # Full feature mix: composite left key, column markers, time ranges.
            arguments = {
                "left": "data/left.csv",
                "left_key": ["id", "batch"],
                "missing": ["NA"],
                "column_missing": ["score=7"],
                "time": "when",
            }
            envelope = await call_envelope(session, "organon_table_probe", arguments)
            expected = python_table_probe(
                root / "data" / "left.csv",
                ["id", "batch"],
                missing=["NA"],
                column_missing=["score=7"],
                time_field="when",
            )
            assert_value_close(envelope["result"], expected)
            assert envelope["result"]["left"]["key"]["incomplete_rows"] == 0
            assert envelope["result"]["left"]["missing_by_column_and_marker"]["score"]["7"] == 1
            assert envelope["result"]["left"]["missing_by_column_and_marker"]["score"]["NA"] == 1
            assert envelope["result"]["left"]["missing_by_column_and_marker"]["score"][""] == 1

            # right_column_missing without a right table is invalid.
            orphan = await call_error(
                session,
                "organon_table_probe",
                {"left": "data/left.csv", "left_key": ["id"], "right_column_missing": ["score=7"]},
            )
            assert orphan["code"] == "invalid_input"

            # TSV inference, explicit delimiter, and a right-side column marker.
            tsv = await call_envelope(
                session, "organon_table_probe", {"left": "extra.tsv", "left_key": ["id"], "delimiter": "tab"}
            )
            expected_tsv = python_table_probe(root / "extra.tsv", ["id"], delimiter="tab")
            assert_value_close(tsv["result"], expected_tsv)

            (root / "right_marked.csv").write_text("id,label\na,x\na,w\nb,z\n", encoding="utf-8")
            marked = await call_envelope(
                session,
                "organon_table_probe",
                {
                    "left": "data/left.csv",
                    "left_key": ["id"],
                    "right": "right_marked.csv",
                    "right_key": ["id"],
                    "right_column_missing": ["label=w"],
                },
            )
            expected_marked = python_table_probe(
                root / "data" / "left.csv",
                ["id"],
                right_path=root / "right_marked.csv",
                right_key=["id"],
                right_column_missing=["label=w"],
            )
            assert_value_close(marked["result"], expected_marked)

            # Sandbox: traversal, absolute path, directory, missing file, byte cap.
            traversal = await call_error(session, "organon_table_probe", {"left": "../outside.csv"})
            assert traversal["code"] == "sandbox_violation"
            absolute = await call_error(session, "organon_table_probe", {"left": outside_absolute})
            assert absolute["code"] == "sandbox_violation"
            missing = await call_error(session, "organon_table_probe", {"left": "data/nope.csv"})
            assert missing["code"] == "not_found"
            (root / "folder.csv").mkdir()
            directory_error = await call_error(session, "organon_table_probe", {"left": "folder.csv"})
            assert directory_error["code"] == "invalid_input"
            capped = await call_error(
                session, "organon_table_probe", {"left": "data/left.csv", "max_bytes": 10}
            )
            assert capped["code"] == "limit_exceeded"
            widened = await call_error(
                session,
                "organon_table_probe",
                {"left": "data/left.csv", "max_bytes": 268435457},
            )
            assert widened["code"] == "invalid_input"

            # CLI parity for the full feature mix (receipts identical to MCP).
            completed = run_cli(
                "table-probe",
                "--left",
                "data/left.csv",
                "--left-key",
                "id,batch",
                "--missing",
                "NA",
                "--column-missing",
                "score=7",
                "--time",
                "when",
                "--root",
                root,
                "--json",
            )
            assert completed.returncode == 0, completed.stderr
            cli_envelope = json.loads(completed.stdout)
            assert cli_envelope["receipt"] == envelope["receipt"]

        run_session(root, valid_body)


def test_table_probe_ten_thousand_rows_with_bom_matches_python_oracle():
    rng = random.Random(20261231)
    with tempfile.TemporaryDirectory(prefix="organon-mcp-big-") as directory:
        root = Path(directory)
        left_lines = ["id,group,value"]
        for index in range(10_000):
            identifier = rng.randint(0, 1_499)
            group = rng.choice(["A", "B", "C", "NA", ""])
            left_lines.append(f"{identifier},{group},{index % 97}")
        right_lines = ["id,label"]
        for identifier in rng.sample(range(2_000), 1_600):
            right_lines.append(f"{identifier},L{identifier}")
        for identifier in range(200):
            right_lines.append(f"{identifier},dup{identifier}")
        left_path = root / "left.csv"
        right_path = root / "right.csv"
        left_path.write_bytes(b"\xef\xbb\xbf" + ("\n".join(left_lines) + "\n").encode("utf-8"))
        right_path.write_text("\n".join(right_lines) + "\n", encoding="utf-8")

        async def body(session, _init):
            arguments = {
                "left": "left.csv",
                "left_key": ["id"],
                "right": "right.csv",
                "right_key": ["id"],
                "missing": ["NA"],
            }
            envelope = await call_envelope(session, "organon_table_probe", arguments)
            assert_receipt(envelope, "table-probe")
            expected = python_table_probe(
                left_path, ["id"], right_path=right_path, right_key=["id"], missing=["NA"]
            )
            assert_value_close(envelope["result"], expected)
            assert envelope["result"]["left"]["rows"] == 10_000
            assert envelope["result"]["left"]["missing_by_column_and_marker"]["group"]["NA"] > 0
            assert envelope["result"]["left"]["missing_by_column_and_marker"]["group"][""] > 0
            assert envelope["result"]["join"]["distinct_many_to_many_keys"] > 0
            assert envelope["result"]["join"]["inner_join_rows"] > 5_000
            assert envelope["result"]["join"]["unmatched_left_rows"] > 0

        run_session(root, body)


def test_skill_audit_passes_published_skills_and_is_content_addressed():
    async def skills_body(session, _init):
        receipts = {}
        for name in PUBLISHED_SKILLS:
            envelope = await call_envelope(session, "organon_skill_audit", {"skill_dir": name})
            assert_receipt(envelope, "skill-audit")
            result = envelope["result"]
            assert result["skill_dir_name"] == name
            assert result["ok"] is True, (name, result["findings"])
            assert result["findings"] == []
            assert set(result["checks"]) == CHECK_NAMES
            assert all(result["checks"].values()), name
            assert len(result["skill_tree_sha256"]) == 64
            assert name not in json.dumps(result["findings"])
            # No absolute local path may leak into the serialized result.
            assert str(REPOSITORY) not in json.dumps(envelope)
            receipts[name] = envelope["receipt"]
        # Determinism: a second session over the same root yields identical receipts.
        repeat = await call_envelope(session, "organon_skill_audit", {"skill_dir": "sample-alpha"})
        assert repeat["receipt"] == receipts["sample-alpha"]

    run_session(SKILLS, skills_body)

    # A copy at a different location with the same folder name hashes identically.
    with tempfile.TemporaryDirectory(prefix="organon-mcp-skills-") as directory:
        root = Path(directory)
        copied = root / "mirror" / "sample-alpha"
        shutil.copytree(SKILLS / "sample-alpha", copied)
        # A second copy at a different depth validates path-independent receipts
        # even if a local checkout carries transient cache files.
        shutil.copytree(SKILLS / "sample-alpha", root / "elsewhere" / "deep" / "sample-alpha")

        async def copy_body(session, _init):
            envelope = await call_envelope(session, "organon_skill_audit", {"skill_dir": "mirror/sample-alpha"})
            assert envelope["result"]["ok"] is True
            second = await call_envelope(
                session, "organon_skill_audit", {"skill_dir": "elsewhere/deep/sample-alpha"}
            )
            assert second["receipt"] == envelope["receipt"]
            assert second["result"] == envelope["result"]

            # Synthetic failing skill in the same sandbox.
            broken = root / "mirror" / "broken-skill"
            (broken / "evals").mkdir(parents=True)
            (broken / "SKILL.md").write_text(
                "---\nname: other-name\ndescription: \"Broken skill\"\n---\n\n"
                "# Broken\n\n[missing guide](references/missing.md#part)\n"
                "[escape](../../outside.md)\n",
                encoding="utf-8",
            )
            (broken / "LICENSE").write_text("MIT\n", encoding="utf-8")
            (root / "outside.md").write_text("# Outside\n", encoding="utf-8")
            bad = await call_envelope(session, "organon_skill_audit", {"skill_dir": "mirror/broken-skill"})
            result = bad["result"]
            assert result["ok"] is False
            assert result["skill_dir_name"] == "broken-skill"
            codes = {finding["code"]: finding for finding in result["findings"]}
            assert "publish_boundary_evals" in codes
            assert "name_mismatch" in codes
            assert codes["broken_link"]["line"] == 8
            assert "link_escapes" in codes and codes["link_escapes"]["line"] == 9
            assert result["checks"]["links_resolved"] is False
            assert result["checks"]["top_level_entries_allowed"] is False
            assert result["checks"]["name_matches_directory"] is False

            escape = await call_error(session, "organon_skill_audit", {"skill_dir": "../.."})
            assert escape["code"] == "sandbox_violation"

        run_session(root, copy_body)


def test_cli_out_is_atomic_and_refuses_overwrite_without_force():
    with tempfile.TemporaryDirectory(prefix="organon-cli-") as directory:
        target = Path(directory) / "audit.json"
        first = run_cli("skill-audit", "--dir", "sample-alpha", "--root", SKILLS, "--out", target)
        assert first.returncode == 0, first.stderr
        assert first.stdout == ""
        original_bytes = target.read_bytes()
        envelope = json.loads(original_bytes.decode("utf-8"))
        assert_receipt(envelope, "skill-audit")
        assert envelope["result"]["ok"] is True
        assert original_bytes.endswith(b"\n")

        # Without --force the existing file is refused and left untouched.
        refused = run_cli("skill-audit", "--dir", "sample-beta", "--root", SKILLS, "--out", target)
        assert refused.returncode != 0
        assert "already exists" in refused.stderr
        assert refused.stdout == ""
        assert target.read_bytes() == original_bytes

        # With --force the file is replaced.
        forced = run_cli(
            "skill-audit", "--dir", "sample-beta", "--root", SKILLS, "--out", target, "--force"
        )
        assert forced.returncode == 0, forced.stderr
        replaced = json.loads(target.read_text(encoding="utf-8"))
        assert replaced["result"]["skill_dir_name"] == "sample-beta"
        assert replaced["receipt"]["input_sha256"] != envelope["receipt"]["input_sha256"]
        leftovers = [path.name for path in Path(directory).iterdir() if path.name.endswith(".tmp")]
        assert leftovers == []

        # --input-json accepts inline JSON and file paths, producing the same receipt.
        inline = run_cli("skill-audit", "--root", SKILLS, "--input-json", '{"skill_dir": "sample-alpha"}')
        assert inline.returncode == 0, inline.stderr
        assert json.loads(inline.stdout)["receipt"] == envelope["receipt"]
        spec_path = Path(directory) / "input.json"
        spec_path.write_text('{"dir": "sample-alpha"}', encoding="utf-8")
        from_file = run_cli("skill-audit", "--root", SKILLS, "--input-json", spec_path)
        assert from_file.returncode == 0, from_file.stderr
        assert json.loads(from_file.stdout)["receipt"] == envelope["receipt"]

        # CLI error paths: non-zero exit, message on stderr, nothing on stdout.
        failure = run_cli("eval-stats", "reliability", "--n", 10, "--k", 1, "--c", 11)
        assert failure.returncode == 2
        assert failure.stdout == ""
        assert "error:" in failure.stderr
        mixed = run_cli("skill-audit", "--dir", "sample-alpha", "--input-json", '{"skill_dir": "x"}')
        assert mixed.returncode == 2 and "not both" in mixed.stderr
        out_with_mcp = run_cli("mcp", "--out", str(target))
        assert out_with_mcp.returncode == 2 and "--out" in out_with_mcp.stderr


def test_context_pack_over_mcp_is_budgeted_sorted_and_sandboxed():
    with tempfile.TemporaryDirectory(prefix="organon-context-") as directory:
        base = Path(directory)
        root = base / "root"
        (root / "sub").mkdir(parents=True)
        (root / "zeta.md").write_bytes(b"0123456789")
        (root / "alpha.md").write_bytes(b"abc")
        (root / "sub" / "mid.txt").write_bytes("héllo 世界".encode())
        (root / "blob.bin").write_bytes(b"\xff\xfe\x00")
        (base / "outside.txt").write_bytes(b"secret")

        async def body(session, _init):
            arguments = {
                "files": ["zeta.md", "alpha.md", "sub/mid.txt", "blob.bin", "alpha.md"],
                "budget_bytes": 12,
            }
            envelope = await call_envelope(session, "organon_context_pack", arguments)
            assert_receipt(envelope, "context-pack")
            result = envelope["result"]
            assert result["schema"] == "organon.context.v1"
            assert result["budget_bytes"] == 12
            assert result["content_bytes_used"] == 12
            assert result["content_bytes_full_candidates"] == 3 + 13 + 10
            assert result["counts"] == {
                "full": 1,
                "truncated": 2,
                "omitted_budget": 0,
                "skipped_non_utf8": 1,
            }
            files = result["files"]
            assert [entry["path"] for entry in files] == ["alpha.md", "sub/mid.txt", "zeta.md"]
            assert [entry["status"] for entry in files] == ["full", "truncated", "truncated"]
            assert files[0]["content"] == "abc"
            assert files[0]["full_sha256"] == sha256_bytes(b"abc")
            assert files[0]["included_sha256"] == sha256_bytes(b"abc")
            truncated_text = files[1]["content"]
            assert truncated_text.encode("utf-8").decode("utf-8") == truncated_text
            assert truncated_text == "héllo "
            assert files[1]["included_bytes"] == 7
            assert files[1]["included_sha256"] == sha256_bytes("héllo ".encode())
            assert files[1]["full_sha256"] == sha256_bytes("héllo 世界".encode())
            assert files[1]["full_bytes"] == 13
            assert files[2]["content"] == "01"
            assert files[2]["included_bytes"] == 2
            assert sum(entry["included_bytes"] for entry in files) == result["content_bytes_used"]
            assert result["unpacked"] == [
                {
                    "path": "blob.bin",
                    "status": "skipped_non_utf8",
                    "full_bytes": 3,
                    "full_sha256": sha256_bytes(b"\xff\xfe\x00"),
                }
            ]
            # packet_id hashes the core object without packet_id/serialized_packet_bytes.
            core = {
                key: value
                for key, value in result.items()
                if key not in ("packet_id", "serialized_packet_bytes")
            }
            assert result["packet_id"] == canonical_sha256(core)
            assert result["serialized_packet_bytes"] == len(canonical_json(core).encode("utf-8"))
            assert result["packet_id"] != envelope["receipt"]["result_sha256"]

            # Deterministic: repeated and permuted inputs give the same packet and receipt.
            repeat = await call_envelope(session, "organon_context_pack", arguments)
            assert repeat == envelope
            permuted = await call_envelope(
                session,
                "organon_context_pack",
                {"files": ["alpha.md", "blob.bin", "zeta.md", "sub/mid.txt"], "budget_bytes": 12},
            )
            assert permuted == envelope

            # Tiny budget: omitted files are explicitly listed, never silently dropped.
            tiny = await call_envelope(
                session,
                "organon_context_pack",
                {"files": ["alpha.md", "zeta.md"], "budget_bytes": 2},
            )
            tiny_result = tiny["result"]
            assert tiny_result["counts"] == {
                "full": 0,
                "truncated": 1,
                "omitted_budget": 1,
                "skipped_non_utf8": 0,
            }
            assert tiny_result["files"][0]["content"] == "ab"
            assert tiny_result["unpacked"] == [
                {
                    "path": "zeta.md",
                    "status": "omitted_budget",
                    "full_bytes": 10,
                    "full_sha256": sha256_bytes(b"0123456789"),
                }
            ]
            assert tiny_result["content_bytes_used"] == 2

            # CLI parity: same canonical input, identical receipt and result.
            completed = run_cli(
                "context-pack",
                "--files",
                "zeta.md,alpha.md",
                "--files",
                "sub/mid.txt",
                "--files",
                "blob.bin",
                "--budget-bytes",
                12,
                "--root",
                root,
                "--json",
            )
            assert completed.returncode == 0, completed.stderr
            cli_envelope = json.loads(completed.stdout)
            assert cli_envelope["receipt"] == envelope["receipt"]
            assert cli_envelope["result"] == result

            # Sandbox: traversal, absolute paths, drive prefixes and budget bounds.
            for bad_files in (
                ["../outside.txt"],
                [str(base / "outside.txt")],
                [DRIVE_PATH],
                ["/etc/passwd"],
            ):
                error = await call_error(session, "organon_context_pack", {"files": bad_files})
                assert error["code"] == "sandbox_violation", bad_files
            for bad_budget in (0, 16777217):
                error = await call_error(
                    session, "organon_context_pack", {"files": ["alpha.md"], "budget_bytes": bad_budget}
                )
                assert error["code"] == "invalid_input"
            missing = await call_error(session, "organon_context_pack", {"files": ["nope.md"]})
            assert missing["code"] == "not_found"
            directory_error = await call_error(session, "organon_context_pack", {"files": ["sub"]})
            assert directory_error["code"] == "invalid_input"

        run_session(root, body)


def test_handoff_create_resume_lifecycle_over_mcp():
    with tempfile.TemporaryDirectory(prefix="organon-handoff-") as directory:
        base = Path(directory)
        root = base / "root"
        (root / "sub").mkdir(parents=True)
        (root / "a.txt").write_bytes(b"alpha\n")
        (root / "sub" / "b.txt").write_bytes(b"beta\n")
        (base / "outside.txt").write_bytes(b"secret")

        async def body(session, _init):
            create_args = {
                "goal": "Prove handoff continuity",
                "constraints": ["no network"],
                "verified_findings": [{"claim": "A", "evidence": "exp-1"}],
                "open_questions": ["What drifts next?"],
                "next_actions": ["Check drift", "Re-run benchmark"],
                "artifacts": ["sub/b.txt", "a.txt"],
            }
            created = await call_envelope(session, "organon_handoff_create", create_args)
            assert_receipt(created, "handoff-create")
            handoff = created["result"]
            handoff_id = handoff["handoff_id"]
            assert len(handoff_id) == 64 and all(c in "0123456789abcdef" for c in handoff_id)
            assert handoff["schema"] == "organon.handoff.v1"
            assert handoff["goal"] == "Prove handoff continuity"
            assert handoff["parent_handoff_id"] is None
            assert handoff["verified_findings"] == [{"claim": "A", "evidence": "exp-1"}]
            assert handoff["artifacts"] == [
                {"path": "a.txt", "sha256": sha256_bytes(b"alpha\n"), "size_bytes": 6},
                {"path": "sub/b.txt", "sha256": sha256_bytes(b"beta\n"), "size_bytes": 5},
            ]
            core = {
                key: value
                for key, value in handoff.items()
                if key not in ("handoff_id", "markdown")
            }
            assert handoff_id == canonical_sha256(core)
            markdown = handoff["markdown"]
            assert markdown.startswith("# Handoff: Prove handoff continuity")
            for fragment in (
                "## Verified findings",
                "- A — evidence: exp-1",
                "## Open questions",
                "## Next actions",
                "## Constraints",
                "## Pinned artifacts (SHA-256)",
                "`a.txt`",
                "`sub/b.txt`",
                f"handoff_id: {handoff_id}",
            ):
                assert fragment in markdown, fragment
            assert str(base) not in json.dumps(created)

            # Clean resume works for both the raw result object and the full envelope.
            clean = await call_envelope(session, "organon_resume", {"handoff_json": handoff})
            assert_receipt(clean, "resume")
            assert clean["result"]["schema"] == "organon.resume.v1"
            assert clean["result"]["handoff_id"] == handoff_id
            assert clean["result"]["status"] == "clean"
            assert clean["result"]["counts"] == {
                "pinned": 2,
                "unchanged": 2,
                "changed": 0,
                "missing": 0,
                "blocked": 0,
            }
            assert clean["result"]["changed"] == []
            assert clean["result"]["missing"] == []
            assert clean["result"]["blocked"] == []
            assert clean["result"]["goal"] == "Prove handoff continuity"
            assert clean["result"]["next_actions"] == ["Check drift", "Re-run benchmark"]
            assert clean["result"]["guidance"] == (
                "All pinned artifacts match handoff digests. "
                "Verified findings and open questions can be resumed as recorded."
            )
            wrapped = await call_envelope(session, "organon_resume", {"handoff_json": created})
            assert wrapped == clean

            # CLI parity: flags produce the same handoff receipt and result; resume matches.
            completed = run_cli(
                "handoff-create",
                "--goal",
                "Prove handoff continuity",
                "--constraint",
                "no network",
                "--finding",
                "A=exp-1",
                "--open-question",
                "What drifts next?",
                "--next-action",
                "Check drift",
                "--next-action",
                "Re-run benchmark",
                "--artifact",
                "sub/b.txt,a.txt",
                "--root",
                root,
                "--json",
            )
            assert completed.returncode == 0, completed.stderr
            cli_created = json.loads(completed.stdout)
            assert cli_created["receipt"] == created["receipt"]
            assert cli_created["result"] == handoff
            handoff_file = root / "handoff.json"
            handoff_file.write_text(json.dumps(created, indent=2), encoding="utf-8")
            cli_resume = run_cli("resume", "--handoff", "handoff.json", "--root", root, "--json")
            assert cli_resume.returncode == 0, cli_resume.stderr
            assert json.loads(cli_resume.stdout) == clean

            # Child handoff links to the parent id via --parent; bad ids are refused.
            child = await call_envelope(
                session,
                "organon_handoff_create",
                {"goal": "Continue", "parent_handoff_id": handoff_id},
            )
            assert child["result"]["parent_handoff_id"] == handoff_id
            assert handoff_id in child["result"]["markdown"]
            parent_cli = run_cli(
                "handoff-create", "--goal", "Continue", "--parent", "handoff.json", "--root", root
            )
            assert parent_cli.returncode == 0, parent_cli.stderr
            assert json.loads(parent_cli.stdout)["receipt"] == child["receipt"]
            bad_parent_id = await call_error(
                session, "organon_handoff_create", {"goal": "Continue", "parent_handoff_id": "ABC"}
            )
            assert bad_parent_id["code"] == "invalid_input"

            # Modify one pinned artifact and delete the other -> drift is reported.
            (root / "sub" / "b.txt").write_bytes(b"beta changed\n")
            (root / "a.txt").unlink()
            drifted = await call_envelope(session, "organon_resume", {"handoff_json": handoff})
            assert drifted["result"]["status"] == "drifted"
            assert drifted["result"]["counts"] == {
                "pinned": 2,
                "unchanged": 0,
                "changed": 1,
                "missing": 1,
                "blocked": 0,
            }
            assert [entry["path"] for entry in drifted["result"]["changed"]] == ["sub/b.txt"]
            assert drifted["result"]["changed"][0] == {
                "path": "sub/b.txt",
                "pinned_sha256": sha256_bytes(b"beta\n"),
                "current_sha256": sha256_bytes(b"beta changed\n"),
            }
            assert drifted["result"]["missing"] == ["a.txt"]
            assert drifted["result"]["blocked"] == []
            assert drifted["result"]["guidance"] == (
                "One or more pinned artifacts changed, are missing, or were blocked. "
                "Re-verify affected evidence and revise dependent claims and next actions before continuing."
            )

            # Tampering with the goal or artifact pin while keeping the old id is rejected.
            tampered_goal = json.loads(json.dumps(handoff))
            tampered_goal["goal"] = "Injected goal"
            error = await call_error(session, "organon_resume", {"handoff_json": tampered_goal})
            assert error["code"] == "handoff_tampered"
            tampered_artifact = json.loads(json.dumps(handoff))
            tampered_artifact["artifacts"][0]["sha256"] = "0" * 64
            error = await call_error(session, "organon_resume", {"handoff_json": tampered_artifact})
            assert error["code"] == "handoff_tampered"
            tampered_file = json.loads(json.dumps(created))
            tampered_file["result"]["goal"] = "Injected goal"
            handoff_file.write_text(json.dumps(tampered_file, indent=2), encoding="utf-8")
            tampered_resume = run_cli("resume", "--handoff", "handoff.json", "--root", root)
            assert tampered_resume.returncode == 2
            assert "handoff_tampered" in tampered_resume.stderr
            tampered_parent = run_cli(
                "handoff-create", "--goal", "Child", "--parent", "handoff.json", "--root", root
            )
            assert tampered_parent.returncode == 2
            assert "handoff_tampered" in tampered_parent.stderr

            # Sandbox: creation rejects escapes; signed escapes are blocked, never read.
            for bad_artifacts in (
                ["../outside.txt"],
                [str(base / "outside.txt")],
                [DRIVE_PATH],
            ):
                error = await call_error(
                    session, "organon_handoff_create", {"goal": "escape", "artifacts": bad_artifacts}
                )
                assert error["code"] == "sandbox_violation", bad_artifacts
            outside_sha = sha256_bytes(b"secret")
            escape_core = {
                "schema": "organon.handoff.v1",
                "goal": "probe escapes",
                "constraints": [],
                "verified_findings": [],
                "open_questions": [],
                "next_actions": [],
                "parent_handoff_id": None,
                "artifacts": [{"path": "../outside.txt", "sha256": outside_sha, "size_bytes": 6}],
            }
            signed_escape = dict(escape_core, handoff_id=canonical_sha256(escape_core))
            blocked = await call_envelope(session, "organon_resume", {"handoff_json": signed_escape})
            assert blocked["result"]["status"] == "drifted"
            assert blocked["result"]["blocked"] == [{"path": "../outside.txt", "reason": "sandbox_escape"}]
            assert blocked["result"]["counts"] == {
                "pinned": 1,
                "unchanged": 0,
                "changed": 0,
                "missing": 0,
                "blocked": 1,
            }
            absolute_core = dict(
                escape_core,
                artifacts=[{"path": DRIVE_PATH, "sha256": outside_sha, "size_bytes": 6}],
            )
            signed_absolute = dict(absolute_core, handoff_id=canonical_sha256(absolute_core))
            error = await call_error(session, "organon_resume", {"handoff_json": signed_absolute})
            assert error["code"] == "invalid_input"
            outside_handoff = run_cli("resume", "--handoff", "../outside.txt", "--root", root)
            assert outside_handoff.returncode == 2
            assert "sandbox_violation" in outside_handoff.stderr

        run_session(root, body)


def test_search_skills_and_get_skill_are_read_only_and_sandboxed():
    with tempfile.TemporaryDirectory(prefix="organon-mcp-library-") as directory:
        root = Path(directory)
        alpha_md = (
            "---\nname: alpha-skill\ndescription: Alpha helper for tests\n---\n\n"
            "# alpha-skill\n\nUse alpha steps carefully.\n"
        )
        beta_md = "---\nname: beta-skill\ndescription: Beta notes\n---\n\n# beta-skill\n\nBody.\n"
        (root / "alpha-skill" / "references").mkdir(parents=True)
        (root / "alpha-skill" / "scripts").mkdir(parents=True)
        (root / "alpha-skill" / "SKILL.md").write_text(alpha_md, encoding="utf-8")
        (root / "alpha-skill" / "references" / "guide.md").write_text("# Guide\n", encoding="utf-8")
        (root / "alpha-skill" / "scripts" / "run.py").write_text("print('ok')\n", encoding="utf-8")
        (root / "beta-skill").mkdir(parents=True)
        (root / "beta-skill" / "SKILL.md").write_text(beta_md, encoding="utf-8")
        # Read back the on-disk bytes: Windows text mode writes CRLF newlines.
        alpha_bytes = (root / "alpha-skill" / "SKILL.md").read_bytes()
        alpha_text = alpha_bytes.decode("utf-8")
        beta_text = (root / "beta-skill" / "SKILL.md").read_bytes().decode("utf-8")
        before = sorted(
            str(path.relative_to(root)).replace("\\", "/") for path in root.rglob("*") if path.is_file()
        )

        async def body(session, init):
            found = await call_envelope(session, "organon_search_skills", {"query": "alpha"})
            assert_receipt(found, "search-skills")
            assert found["result"]["query"] == "alpha"
            assert found["result"]["count"] == 1
            hit = found["result"]["results"][0]
            assert hit["name"] == "alpha-skill"
            assert hit["score"] == 6
            assert hit["description"] == "Alpha helper for tests"
            assert hit["est_tokens"] == (len(alpha_bytes) + 3) // 4

            repeated = await call_envelope(
                session, "organon_search_skills", {"query": "alpha", "limit": 5}
            )
            assert repeated["receipt"]["result_sha256"] == found["receipt"]["result_sha256"]
            assert repeated["receipt"]["input_sha256"] != found["receipt"]["input_sha256"]

            listed = await call_envelope(session, "organon_search_skills", {})
            assert_receipt(listed, "search-skills")
            assert [entry["name"] for entry in listed["result"]["results"]] == ["alpha-skill", "beta-skill"]
            assert all(entry["score"] == 0 for entry in listed["result"]["results"])
            limited = await call_envelope(session, "organon_search_skills", {"query": "", "limit": 1})
            assert limited["result"]["count"] == 1
            assert limited["result"]["results"][0]["name"] == "alpha-skill"

            for arguments in (
                {"query": "a", "limit": 0},
                {"query": "a", "limit": 51},
                {"query": 5},
                {"query": "a", "extra": True},
            ):
                error = await call_error(session, "organon_search_skills", arguments)
                assert error["code"] == "invalid_input", arguments

            truncated = await call_envelope(
                session, "organon_get_skill", {"name": "alpha-skill", "max_bytes": 24}
            )
            assert_receipt(truncated, "get-skill")
            result = truncated["result"]
            assert result["name"] == "alpha-skill"
            assert result["description"] == "Alpha helper for tests"
            assert result["truncated"] is True
            assert result["returned_bytes"] == 24
            assert result["content"] == alpha_text[:24]
            assert result["bytes"] == len(alpha_bytes)
            assert result["references"] == ["references/guide.md"]

            by_default = await call_envelope(session, "organon_get_skill", {"name": "beta-skill"})
            explicit = await call_envelope(
                session, "organon_get_skill", {"name": "beta-skill", "max_bytes": 65536}
            )
            assert by_default == explicit
            assert by_default["result"]["truncated"] is False
            assert by_default["result"]["content"] == beta_text
            assert by_default["result"]["references"] == []

            for hostile in ("../escape", "nested/name", "a\\b", "..", ".hidden"):
                error = await call_error(session, "organon_get_skill", {"name": hostile})
                assert error["code"] == "sandbox_violation", hostile
            assert (await call_error(session, "organon_get_skill", {"name": "nope"}))["code"] == "not_found"
            assert (await call_error(session, "organon_get_skill", {"name": ""}))["code"] == "invalid_input"
            assert (await call_error(session, "organon_get_skill", {"name": "alpha-skill", "max_bytes": 0}))[
                "code"
            ] == "invalid_input"
            assert (
                await call_error(session, "organon_get_skill", {"name": "alpha-skill", "max_bytes": 262145})
            )["code"] == "invalid_input"
            assert (
                await call_error(session, "organon_get_skill", {"name": "alpha-skill", "bogus": 1})
            )["code"] == "invalid_input"

        run_session(root, body)
        after = sorted(
            str(path.relative_to(root)).replace("\\", "/") for path in root.rglob("*") if path.is_file()
        )
        assert after == before


def test_hub_matrix_over_mcp_is_read_only_and_receipted():
    with tempfile.TemporaryDirectory(prefix="organon-mcp-hub-") as directory:
        root = Path(directory)
        (root / "demo-skill").mkdir(parents=True)
        (root / "demo-skill" / "SKILL.md").write_text(
            "---\nname: demo-skill\ndescription: Demo skill for the hub matrix\n---\n\n# Demo\n\nBody.\n",
            encoding="utf-8",
        )
        (root / "demo-skill" / "LICENSE").write_text("MIT License\n", encoding="utf-8")
        before = sorted(path.name for path in root.rglob("*"))

        async def body(session, init):
            matrix = await call_envelope(session, "organon_hub_matrix", {})
            assert_receipt(matrix, "hub-matrix")
            result = matrix["result"]
            for key in ("library", "targets", "matrix_rows", "shared_directories", "conflicts", "summary"):
                assert key in result, key
            library = [entry for entry in result["library"] if entry["name"] == "demo-skill"]
            assert len(library) == 1
            assert len(library[0]["tree_sha256"]) == 64
            assert library[0]["files_count"] >= 2
            assert library[0]["est_tokens"] > 0
            assert result["summary"]["library_count"] >= 1
            extra = await call_error(session, "organon_hub_matrix", {"bogus": True})
            assert extra["code"] == "invalid_input"

            repeated = await call_envelope(session, "organon_hub_matrix", {})
            assert repeated["receipt"] == matrix["receipt"]

        run_session(root, body)
        after = sorted(path.name for path in root.rglob("*"))
        assert after == before
        assert not (root / ".organon" / "targets.json").exists()


if __name__ == "__main__":
    sys.exit(pytest.main([__file__, "-q"]))

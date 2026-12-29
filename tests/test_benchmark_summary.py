"""Unit tests for benchmark trial recording and receipt-verified summaries.

These tests use synthetic CSV rows in a temporary directory, so they never
run timed benchmarks. They cover the audit rule that a summary may claim
identical receipts only after checking the recorded digests.
"""
import csv
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]
INPUT_SHA = "a" * 64
RESULT_SHA = "b" * 64


def load_module(name, relative):
    path = REPOSITORY / relative
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    previous = sys.dont_write_bytecode
    sys.dont_write_bytecode = True
    try:
        spec.loader.exec_module(module)
    finally:
        sys.dont_write_bytecode = previous
    return module


BENCH = load_module("organon_bench_table_probe_test", "benchmarks/bench_table_probe.py")
SUMMARIZE = load_module("organon_summarize_table_probe_test", "benchmarks/summarize_table_probe.py")
SKILL_PROBE = load_module("organon_skill_table_probe_test", "tests/oracle/table_probe.py")


def make_row(index, **overrides):
    py_seconds = round(0.50 + index * 0.02, 6)
    rust_seconds = round(0.10 + index * 0.005, 6)
    row = {
        "timestamp_utc": f"2026-01-01T00:00:0{index}Z",
        "left_rows": 1000,
        "right_rows": 120,
        "python_seconds": py_seconds,
        "rust_cli_seconds": rust_seconds,
        "speedup": round(py_seconds / rust_seconds, 2),
        "exact_result_match": True,
        "inner_join_rows": 250,
        "input_sha256": INPUT_SHA,
        "result_sha256": RESULT_SHA,
        "python_result_sha256": RESULT_SHA,
    }
    row.update(overrides)
    return row


def write_rows(path, rows, overwrite=False):
    for index, row in enumerate(rows):
        BENCH.write_trial_row(path, row, overwrite=overwrite and index == 0)


class SummaryVerificationTests(unittest.TestCase):
    def test_valid_trials_write_summary_with_verified_digests(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            trials = base / "trials.csv"
            out_dir = base / "out"
            write_rows(trials, [make_row(index) for index in range(5)])

            summary = SUMMARIZE.summarize(trials, out_dir, plot=False, repo=REPOSITORY)

            self.assertTrue(summary["exact_result_match_all"])
            self.assertTrue(summary["receipts_identical"])
            self.assertEqual(summary["input_sha256"], INPUT_SHA)
            self.assertEqual(summary["result_sha256"], RESULT_SHA)
            self.assertEqual(summary["python_result_sha256"], RESULT_SHA)
            self.assertTrue(summary["python_receipt_matches_rust"])
            self.assertEqual(summary["repetitions"], 5)
            verification = summary["receipt_verification"]
            self.assertEqual(verification["trials_checked"], 5)
            self.assertEqual(verification["distinct_input_sha256"], 1)
            self.assertEqual(verification["distinct_result_sha256"], 1)
            self.assertEqual(verification["result_digest_short"], RESULT_SHA[:12])
            self.assertIn("result_sha256", verification["what_is_hashed"])

            on_disk = json.loads((out_dir / "summary.json").read_text(encoding="utf-8"))
            self.assertEqual(on_disk, summary)
            summary_csv = (out_dir / "summary.csv").read_text(encoding="utf-8")
            self.assertIn("result_sha256", summary_csv.splitlines()[0])
            self.assertIn(RESULT_SHA, summary_csv)
            self.assertFalse((out_dir / "table_probe_speedup.png").exists())
            leftovers = [p.name for p in out_dir.iterdir() if p.name.endswith(".tmp")]
            self.assertEqual(leftovers, [])

            # code_pin uses repository-relative POSIX paths only, and no local path leaks.
            self.assertEqual(set(summary["code_pin"]), set(SUMMARIZE.CODE_PIN_FILES))
            for relative in summary["code_pin"]:
                self.assertFalse(Path(relative).is_absolute())
                self.assertNotIn("\\", relative)
                self.assertEqual(len(summary["code_pin"][relative]), 64)
            serialized = (out_dir / "summary.json").read_text(encoding="utf-8")
            self.assertNotIn(str(REPOSITORY), serialized)
            self.assertNotIn(str(out_dir), serialized)

    def test_tampered_receipt_row_is_rejected_without_writing(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            trials = base / "trials.csv"
            out_dir = base / "out"
            rows = [make_row(index) for index in range(4)]
            rows[2]["result_sha256"] = "c" * 64
            rows[2]["python_result_sha256"] = "c" * 64
            write_rows(trials, rows)

            with self.assertRaises(ValueError):
                SUMMARIZE.summarize(trials, out_dir, plot=False, repo=REPOSITORY)
            self.assertFalse((out_dir / "summary.json").exists())
            self.assertFalse((out_dir / "summary.csv").exists())
            self.assertFalse((out_dir / "table_probe_speedup.png").exists())

    def test_python_and_rust_result_digest_must_agree(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            trials = base / "trials.csv"
            out_dir = base / "out"
            # Rust digests are identical across trials, but Python canonical JSON disagrees.
            rows = [make_row(index) for index in range(3)]
            for row in rows:
                row["python_result_sha256"] = "d" * 64
            write_rows(trials, rows)
            with self.assertRaises(ValueError):
                SUMMARIZE.summarize(trials, out_dir, plot=False, repo=REPOSITORY)
            self.assertFalse((out_dir / "summary.json").exists())

            # Likewise, differing input digests across trials block the summary.
            rows = [make_row(index) for index in range(3)]
            rows[1]["input_sha256"] = "e" * 64
            write_rows(trials, rows, overwrite=True)
            with self.assertRaises(ValueError):
                SUMMARIZE.summarize(trials, out_dir, plot=False, repo=REPOSITORY)
            self.assertFalse((out_dir / "summary.json").exists())

    def test_failed_match_single_row_and_malformed_digest_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            trials = base / "trials.csv"
            out_dir = base / "out"

            rows = [make_row(index) for index in range(3)]
            rows[1]["exact_result_match"] = False
            write_rows(trials, rows)
            with self.assertRaises(ValueError):
                SUMMARIZE.summarize(trials, out_dir, plot=False, repo=REPOSITORY)

            write_rows(trials, [make_row(0)], overwrite=True)
            with self.assertRaises(ValueError):
                SUMMARIZE.summarize(trials, out_dir, plot=False, repo=REPOSITORY)

            rows = [make_row(index) for index in range(2)]
            rows[0]["result_sha256"] = "B" * 64
            rows[0]["python_result_sha256"] = "B" * 64
            write_rows(trials, rows, overwrite=True)
            with self.assertRaises(ValueError):
                SUMMARIZE.summarize(trials, out_dir, plot=False, repo=REPOSITORY)

            rows = [make_row(index) for index in range(2)]
            rows[0]["python_seconds"] = "not-a-number"
            write_rows(trials, rows, overwrite=True)
            with self.assertRaises(ValueError):
                SUMMARIZE.summarize(trials, out_dir, plot=False, repo=REPOSITORY)

            self.assertFalse(out_dir.exists() and any(out_dir.iterdir()))

    def test_stale_trials_csv_schema_is_rejected_before_verification(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            trials = base / "trials.csv"
            out_dir = base / "out"
            old_header = [
                "timestamp_utc",
                "left_rows",
                "right_rows",
                "python_seconds",
                "rust_cli_seconds",
                "speedup",
                "exact_result_match",
                "inner_join_rows",
            ]
            with trials.open("w", encoding="utf-8", newline="") as handle:
                writer = csv.writer(handle)
                writer.writerow(old_header)
                writer.writerow(["2026-01-01T00:00:00Z", 1000, 120, 0.5, 0.1, 5.0, True, 250])
                writer.writerow(["2026-01-01T00:00:01Z", 1000, 120, 0.5, 0.1, 5.0, True, 250])
            with self.assertRaises(ValueError):
                SUMMARIZE.summarize(trials, out_dir, plot=False, repo=REPOSITORY)
            self.assertFalse((out_dir / "summary.json").exists())

    @unittest.skipUnless(importlib.util.find_spec("matplotlib") is not None, "matplotlib not installed")
    def test_figure_title_contains_verified_digest_prefix(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            trials = base / "trials.csv"
            out_dir = base / "out"
            write_rows(trials, [make_row(index) for index in range(3)])
            summary = SUMMARIZE.summarize(trials, out_dir, plot=True, repo=REPOSITORY)
            self.assertEqual(summary["result_sha256"], RESULT_SHA)
            figure = out_dir / "table_probe_speedup.png"
            self.assertTrue(figure.is_file())
            self.assertGreater(figure.stat().st_size, 1000)
            self.assertEqual([p.name for p in out_dir.iterdir() if p.name.endswith(".tmp")], [])


class TrialWriterTests(unittest.TestCase):
    def test_csv_out_refuses_stale_header_and_overwrite_rewrites(self):
        with tempfile.TemporaryDirectory() as directory:
            target = Path(directory) / "trials.csv"
            target.write_text("timestamp_utc,old_column\n2026-01-01T00:00:00Z,1\n", encoding="utf-8")
            original = target.read_bytes()
            with self.assertRaises(ValueError):
                BENCH.write_trial_row(target, make_row(0))
            self.assertEqual(target.read_bytes(), original)

            BENCH.write_trial_row(target, make_row(0), overwrite=True)
            with target.open("r", encoding="utf-8", newline="") as handle:
                rows = list(csv.reader(handle))
            self.assertEqual(rows[0], BENCH.TRIAL_COLUMNS)
            self.assertEqual(len(rows), 2)
            header_index = {name: index for index, name in enumerate(rows[0])}
            self.assertEqual(rows[1][header_index["input_sha256"]], INPUT_SHA)
            self.assertEqual(rows[1][header_index["result_sha256"]], RESULT_SHA)
            self.assertEqual(rows[1][header_index["python_result_sha256"]], RESULT_SHA)

            # Matching headers append without duplicating the header row.
            BENCH.write_trial_row(target, make_row(1))
            with target.open("r", encoding="utf-8", newline="") as handle:
                rows = list(csv.reader(handle))
            self.assertEqual(len(rows), 3)
            self.assertEqual(rows[0], BENCH.TRIAL_COLUMNS)


class CanonicalHashTests(unittest.TestCase):
    def test_canonical_json_sorts_keys_is_compact_and_keeps_utf8(self):
        self.assertEqual(
            BENCH.canonical_json({"b": 1, "a": {"d": 2, "c": [3, {"z": 1, "y": 2}]}}),
            '{"a":{"c":[3,{"y":2,"z":1}],"d":2},"b":1}',
        )
        self.assertEqual(BENCH.canonical_json({"x": "héllo 世界"}), '{"x":"héllo 世界"}')

    def test_result_receipt_formula_matches_known_fraction_float(self):
        expected = {"join": {"inner_join_rows": 4, "inner_rows_per_left_row": 4 / 3}}
        digest = BENCH.python_result_receipt_sha256(
            {"tool": "table-probe", "engine": "organon-rust", "version": "0.1.0"}, expected
        )
        manual = BENCH.canonical_sha256(
            {
                "tool": "table-probe",
                "engine": "organon-rust",
                "version": "0.1.0",
                "result": expected,
            }
        )
        self.assertEqual(digest, manual)
        self.assertEqual(len(digest), 64)
        self.assertIn('"inner_rows_per_left_row":1.3333333333333333', BENCH.canonical_json(expected))

    def test_release_binary_result_hash_equals_python_canonical_hash(self):
        env_bin = os.environ.get("ORGANON_BIN")
        if env_bin:
            binary = Path(env_bin)
            if not binary.is_file() and Path(f"{env_bin}.exe").is_file():
                binary = Path(f"{env_bin}.exe")
        else:
            binary = REPOSITORY / "rust" / "target" / "release" / ("organon.exe" if os.name == "nt" else "organon")
        if not binary.is_file():
            self.skipTest("release binary not built")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "left.csv").write_text("id,group,value\n1,A,1\n1,NA,2\n2,B,3\n", encoding="utf-8")
            (root / "right.csv").write_text("id,label\n1,x\n1,y\n3,z\n", encoding="utf-8")
            left, left_keys = SKILL_PROBE.read_table(root / "left.csv", keys=["id"], missing=["NA"])
            right, right_keys = SKILL_PROBE.read_table(root / "right.csv", keys=["id"], missing=["NA"])
            expected = {"left": left, "right": right, "join": SKILL_PROBE.join_counts(left, left_keys, right, right_keys)}
            completed = subprocess.run(
                [
                    str(binary),
                    "table-probe",
                    "--left",
                    "left.csv",
                    "--left-key",
                    "id",
                    "--right",
                    "right.csv",
                    "--right-key",
                    "id",
                    "--missing",
                    "NA",
                    "--root",
                    str(root),
                ],
                capture_output=True,
                text=True,
                encoding="utf-8",
                timeout=120,
                check=False,
            )
            self.assertEqual(completed.returncode, 0, completed.stderr)
            envelope = json.loads(completed.stdout)
            self.assertEqual(envelope["result"], expected)
            self.assertEqual(
                BENCH.python_result_receipt_sha256(envelope, expected),
                envelope["receipt"]["result_sha256"],
            )


if __name__ == "__main__":
    unittest.main()

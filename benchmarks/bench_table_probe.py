"""Benchmark the pure-Python table_probe reference against the native CLI.

The script generates two CSV files in a temporary directory outside the
repository, times ``table_probe.read_table`` + ``join_counts`` in-process and
``organon table-probe`` as a subprocess, verifies that both produce exactly
the same result object, and reports JSON (plus an optional CSV row).

The Rust number is subprocess wall time, so it includes process start-up
(typically a few milliseconds). The Python number excludes interpreter
start-up because the module is already imported. Memory notes: the Python
reference keeps only per-key counters in this workload as well; the Rust
engine uses ``O(distinct keys)`` memory and never stores rows.

Receipt evidence recorded per trial
-----------------------------------
Every CSV row records ``input_sha256`` and ``result_sha256`` from the Rust
envelope receipt plus ``python_result_sha256``: the same ``result_sha256``
formula recomputed in Python over the Python reference result using compact
sorted-key JSON (``sort_keys=True``, ``separators=(",", ":")``,
``ensure_ascii=False``, arrays in order). On matching results the Python hash
equals the Rust receipt hash, so ``summarize_table_probe.py`` can verify
identical receipts and cross-engine agreement from the CSV alone.

Usage (defaults generate 500,000 left rows and 50,000 right keys):

    python benchmarks/bench_table_probe.py
    python benchmarks/bench_table_probe.py --rows 500000 --right-rows 50000 \
        --json-out bench.json --csv-out bench.csv

Existing ``--csv-out`` files are only appended to when their header matches
the current columns; pass ``--overwrite`` to replace a stale-schema file.

Set ORGANON_BIN or pass --binary to point at the compiled binary; otherwise
rust/target/release/organon(.exe) is used.
"""
from __future__ import annotations

import argparse
import csv
import datetime as dt
import hashlib
import importlib.util
import json
import os
import random
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]

TRIAL_COLUMNS = [
    "timestamp_utc",
    "left_rows",
    "right_rows",
    "python_seconds",
    "rust_cli_seconds",
    "speedup",
    "exact_result_match",
    "inner_join_rows",
    "input_sha256",
    "result_sha256",
    "python_result_sha256",
]


def load_table_probe():
    path = REPOSITORY / "tests" / "oracle" / "table_probe.py"
    spec = importlib.util.spec_from_file_location("organon_table_probe_bench_oracle", path)
    module = importlib.util.module_from_spec(spec)
    previous = sys.dont_write_bytecode
    sys.dont_write_bytecode = True
    try:
        spec.loader.exec_module(module)
    finally:
        sys.dont_write_bytecode = previous
    return module


TABLE_PROBE = load_table_probe()


def canonical_json(value) -> str:
    """Compact canonical JSON matching ``rust/src/receipt.rs``.

    Object keys are sorted at every depth, arrays keep their order, output is
    UTF-8 (no ASCII escaping) and contains no insignificant whitespace.
    """
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False)


def canonical_sha256(value) -> str:
    return hashlib.sha256(canonical_json(value).encode("utf-8")).hexdigest()


def python_result_receipt_sha256(envelope: dict, expected_result: dict) -> str:
    """Recompute the Rust ``result_sha256`` receipt over the Python result."""
    return canonical_sha256(
        {
            "tool": envelope["tool"],
            "engine": envelope["engine"],
            "version": envelope["version"],
            "result": expected_result,
        }
    )


def write_trial_row(csv_out: Path, row: dict[str, object], overwrite: bool = False) -> None:
    """Write one trial row in ``TRIAL_COLUMNS`` order.

    Refuses to append to an existing file whose header differs from the
    current schema unless ``overwrite`` is true, so stale-schema rows can
    never mix with current ones.
    """
    csv_out = Path(csv_out)
    existing_header = None
    exists = csv_out.exists()
    if exists:
        with csv_out.open("r", encoding="utf-8", newline="") as handle:
            existing_header = next(csv.reader(handle), None)
        if existing_header != TRIAL_COLUMNS and not overwrite:
            raise ValueError(
                f"{csv_out.name} has a different CSV header; refusing to append stale-schema rows "
                "(pass --overwrite or use a fresh file)"
            )
    csv_out.parent.mkdir(parents=True, exist_ok=True)
    write_header = overwrite or not exists
    mode = "w" if write_header else "a"
    with csv_out.open(mode, encoding="utf-8", newline="") as handle:
        writer = csv.writer(handle)
        if write_header:
            writer.writerow(TRIAL_COLUMNS)
        writer.writerow([row[column] for column in TRIAL_COLUMNS])


def find_binary(explicit: str | None) -> Path | None:
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit))
    env = os.environ.get("ORGANON_BIN")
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


def generate_tables(left_path: Path, right_path: Path, rows: int, right_rows: int, seed: int) -> int:
    rng = random.Random(seed)
    key_space = max(rows // 4, 1)
    groups = ["A", "B", "C", "NA", ""]
    with left_path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.writer(handle)
        writer.writerow(["id", "group", "value"])
        for index in range(rows):
            writer.writerow([rng.randrange(key_space), rng.choice(groups), index % 1000])
    distinct_right = min(right_rows, key_space * 2)
    right_keys = rng.sample(range(key_space * 2), distinct_right)
    duplicates = max(distinct_right // 10, 1)
    with right_path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.writer(handle)
        writer.writerow(["id", "label"])
        for identifier in right_keys:
            writer.writerow([identifier, f"L{identifier}"])
        for identifier in right_keys[:duplicates]:
            writer.writerow([identifier, f"D{identifier}"])
    return distinct_right + min(duplicates, distinct_right)


def python_reference(left_path: Path, right_path: Path) -> tuple[dict, float]:
    started = time.perf_counter()
    left, left_keys = TABLE_PROBE.read_table(left_path, keys=["id"], missing=["NA"])
    right, right_keys = TABLE_PROBE.read_table(right_path, keys=["id"], missing=["NA"])
    result = {"left": left, "right": right, "join": TABLE_PROBE.join_counts(left, left_keys, right, right_keys)}
    elapsed = time.perf_counter() - started
    return result, elapsed


def rust_cli(binary: Path, root: Path) -> tuple[dict, float]:
    command = [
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
    ]
    started = time.perf_counter()
    completed = subprocess.run(
        command, capture_output=True, text=True, encoding="utf-8", timeout=600, check=False
    )
    elapsed = time.perf_counter() - started
    if completed.returncode != 0:
        raise SystemExit(f"organon table-probe failed ({completed.returncode}): {completed.stderr.strip()}")
    return json.loads(completed.stdout), elapsed


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rows", type=int, default=500_000, help="Left table rows to generate (default 500000).")
    parser.add_argument("--right-rows", type=int, default=50_000, help="Distinct right keys (default 50000).")
    parser.add_argument("--seed", type=int, default=20261229, help="Random seed for data generation.")
    parser.add_argument("--binary", default=None, help="Path to the organon binary (default: ORGANON_BIN or release build).")
    parser.add_argument("--json-out", type=Path, default=None, help="Write the benchmark report as JSON here.")
    parser.add_argument("--csv-out", type=Path, default=None, help="Append one result row to this CSV file.")
    parser.add_argument(
        "--overwrite",
        action="store_true",
        help="Replace an existing --csv-out file (required when its header differs from the current columns).",
    )
    args = parser.parse_args(argv)

    if args.rows < 1 or args.right_rows < 1:
        raise SystemExit("--rows and --right-rows must be positive")
    binary = find_binary(args.binary)
    if binary is None:
        raise SystemExit("organon binary not found; run cargo build --release --manifest-path rust/Cargo.toml")

    with tempfile.TemporaryDirectory(prefix="organon-bench-") as directory:
        root = Path(directory)
        left_path = root / "left.csv"
        right_path = root / "right.csv"
        right_rows_actual = generate_tables(left_path, right_path, args.rows, args.right_rows, args.seed)
        left_bytes = left_path.stat().st_size
        right_bytes = right_path.stat().st_size

        expected, python_seconds = python_reference(left_path, right_path)
        envelope, rust_seconds = rust_cli(binary, root)

    actual = envelope["result"]
    match = actual == expected
    receipt = envelope["receipt"]
    python_result_sha256 = python_result_receipt_sha256(envelope, expected)
    receipt_result_digest_matches = python_result_sha256 == receipt["result_sha256"]
    report = {
        "generated": {
            "left_rows": args.rows,
            "right_rows": right_rows_actual,
            "left_bytes": left_bytes,
            "right_bytes": right_bytes,
        },
        "python_reference_seconds": round(python_seconds, 6),
        "rust_cli_seconds": round(rust_seconds, 6),
        "speedup_cli_over_python": round(python_seconds / rust_seconds, 2) if rust_seconds > 0 else None,
        "exact_result_match": match,
        "python_result_sha256": python_result_sha256,
        "receipt_result_digest_matches_python": receipt_result_digest_matches,
        "inner_join_rows": actual["join"]["inner_join_rows"],
        "distinct_many_to_many_keys": actual["join"]["distinct_many_to_many_keys"],
        "timing_note": (
            "Python time is in-process (module imported, no interpreter start-up); "
            "Rust time is subprocess wall time including process start-up (~few ms)."
        ),
        "receipt": receipt,
    }
    print(json.dumps(report, indent=2))
    if args.json_out is not None:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    if args.csv_out is not None:
        row = {
            "timestamp_utc": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "left_rows": args.rows,
            "right_rows": right_rows_actual,
            "python_seconds": report["python_reference_seconds"],
            "rust_cli_seconds": report["rust_cli_seconds"],
            "speedup": report["speedup_cli_over_python"],
            "exact_result_match": match,
            "inner_join_rows": report["inner_join_rows"],
            "input_sha256": receipt["input_sha256"],
            "result_sha256": receipt["result_sha256"],
            "python_result_sha256": python_result_sha256,
        }
        try:
            write_trial_row(args.csv_out, row, overwrite=args.overwrite)
        except ValueError as error:
            raise SystemExit(f"error: {error}") from error
    return 0 if (match and receipt_result_digest_matches) else 1


if __name__ == "__main__":
    raise SystemExit(main())

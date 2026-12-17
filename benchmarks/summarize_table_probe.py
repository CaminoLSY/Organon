"""Summarize repeated table_probe benchmark trials and render a figure.

The summary is written only after ``trials.csv`` passes receipt verification:
at least two trials, every trial an exact match with the Python oracle, one
identical ``input_sha256`` and one identical Rust ``result_sha256`` across all
trials, and one identical ``python_result_sha256`` (canonical JSON of the
Python reference result put through the same receipt formula) that equals the
Rust ``result_sha256``. If any check fails, ``summarize`` raises
``ValueError`` (``TrialVerificationError``) and writes nothing.
"""
from __future__ import annotations

import argparse
import csv
import hashlib
import io
import json
import math
import os
import platform
import re
import statistics
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
HEX64 = re.compile(r"^[0-9a-f]{64}$")
REQUIRED_COLUMNS = (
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
)
CODE_PIN_FILES = (
    "benchmarks/bench_table_probe.py",
    "benchmarks/summarize_table_probe.py",
    "tests/oracle/table_probe.py",
    "rust/Cargo.lock",
    "rust/src/table_probe.rs",
)
WHAT_IS_HASHED = (
    "Rust receipt input_sha256 = SHA-256(canonical({'tool','input'})) over file SHA-256 digests, "
    "sizes and normalized parameters; result_sha256 = SHA-256(canonical({'tool','engine','version',"
    "'result'})) with sorted object keys, compact separators and UTF-8 JSON. python_result_sha256 "
    "applies the same result_sha256 formula to the Python reference result and must equal "
    "result_sha256 on every trial."
)


class TrialVerificationError(ValueError):
    """Raised when ``trials.csv`` cannot support the claimed receipt evidence."""


def atomic_write_bytes(path: Path, data: bytes) -> None:
    """Write ``data`` to a sibling temp file and atomically replace ``path``."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    try:
        tmp.write_bytes(data)
        os.replace(tmp, path)
    except BaseException:
        tmp.unlink(missing_ok=True)
        raise


def load_trials(trials_csv: Path) -> list[dict[str, str]]:
    trials_csv = Path(trials_csv)
    if not trials_csv.is_file():
        raise TrialVerificationError(f"trials CSV not found: {trials_csv.name}")
    with trials_csv.open("r", encoding="utf-8", newline="") as handle:
        reader = csv.DictReader(handle)
        fieldnames = reader.fieldnames or []
        missing = [column for column in REQUIRED_COLUMNS if column not in fieldnames]
        if missing:
            raise TrialVerificationError(
                "trials CSV is missing required receipt columns: " + ", ".join(missing)
            )
        rows = list(reader)
    if not rows:
        raise TrialVerificationError("trials CSV has no data rows")
    for index, row in enumerate(rows):
        for column in REQUIRED_COLUMNS:
            if row.get(column) is None:
                raise TrialVerificationError(f"trial {index + 1} is missing a value for {column}")
    return rows


def _single_value(rows: list[dict[str, str]], column: str) -> str:
    values = {row[column] for row in rows}
    if len(values) != 1:
        raise TrialVerificationError(
            f"trials disagree on {column}: {len(values)} distinct values recorded"
        )
    return next(iter(values))


def verify_trials(rows: list[dict[str, str]]) -> dict[str, str]:
    """Verify every claim the summary makes about receipts and exactness."""
    if len(rows) < 2:
        raise TrialVerificationError("at least two verified trials are required for a summary")
    for index, row in enumerate(rows):
        match = row["exact_result_match"].strip()
        if match != "True":
            raise TrialVerificationError(
                f"trial {index + 1} did not match the Python oracle (exact_result_match={match!r})"
            )
        for column in ("input_sha256", "result_sha256", "python_result_sha256"):
            value = row[column].strip()
            if not HEX64.fullmatch(value):
                raise TrialVerificationError(
                    f"trial {index + 1} has a malformed {column}: {value!r} is not 64 lowercase hex"
                )

    input_sha256 = _single_value(rows, "input_sha256")
    result_sha256 = _single_value(rows, "result_sha256")
    python_result_sha256 = _single_value(rows, "python_result_sha256")
    if python_result_sha256 != result_sha256:
        raise TrialVerificationError(
            "python_result_sha256 differs from the Rust result_sha256; canonical JSON "
            "does not reproduce the receipt and receipts cannot be called identical"
        )
    # A summary mixes trials only when the workload and join counts are identical.
    for column in ("left_rows", "right_rows", "inner_join_rows"):
        _single_value(rows, column)
    return {
        "input_sha256": input_sha256,
        "result_sha256": result_sha256,
        "python_result_sha256": python_result_sha256,
    }


def _timing_stats(xs: list[float]) -> dict[str, float]:
    q = statistics.quantiles(xs, n=4, method="inclusive")
    med = statistics.median(xs)
    return {
        "median_s": round(med, 6),
        "iqr_s": round(q[2] - q[0], 6),
        "min_s": round(min(xs), 6),
        "max_s": round(max(xs), 6),
    }


def _render_figure(
    out_dir: Path,
    py_s: dict[str, float],
    rs_s: dict[str, float],
    left_rows: int,
    speedup: float,
    trials: int,
    result_sha256: str,
) -> None:
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    plt.rcParams.update({
        "font.family": "sans-serif",
        "font.sans-serif": ["DejaVu Sans", "Arial", "Helvetica"],
        "axes.edgecolor": "#475569",
        "figure.facecolor": "#FFFFFF",
        "axes.facecolor": "#FFFFFF",
    })
    fig, ax = plt.subplots(figsize=(7.2, 4.2))
    labels = ["Python reference\n(in-process)", "Rust CLI\n(subprocess wall)"]
    meds = [py_s["median_s"], rs_s["median_s"]]
    iqrs = [py_s["iqr_s"], rs_s["iqr_s"]]
    colors = ["#1B365D", "#2A7B6F"]
    bars = ax.bar([0, 1], meds, yerr=iqrs, width=0.5, color=colors, capsize=6, zorder=3)
    for b, m in zip(bars, meds):
        ax.text(
            b.get_x() + b.get_width() / 2,
            m + max(iqrs) + 0.05,
            f"{m:.3f} s",
            ha="center",
            va="bottom",
            fontsize=10,
            fontweight="bold",
            color="#0F172A",
        )
    ax.set_xticks([0, 1])
    ax.set_xticklabels(labels, fontsize=10)
    ax.set_ylabel("Wall time (s), median with IQR bars", fontsize=10, color="#0F172A")
    ax.set_ylim(0, max(meds) * 1.32)
    ax.spines["top"].set_visible(False)
    ax.spines["right"].set_visible(False)
    ax.grid(True, axis="y", color="#E2E8F0", linewidth=0.8, zorder=0)
    ax.set_axisbelow(True)
    ax.set_title(
        f"Table-probe on {left_rows:,} rows ({speedup}x faster)\n"
        f"Exact match in all {trials} trials; identical receipt sha256 {result_sha256[:12]}",
        fontsize=11,
        color="#0F172A",
        pad=12,
    )
    fig.tight_layout()
    tmp = out_dir / f".table_probe_speedup.{os.getpid()}.tmp.png"
    try:
        fig.savefig(tmp, dpi=200, bbox_inches="tight", facecolor="#FFFFFF")
        os.replace(tmp, out_dir / "table_probe_speedup.png")
    except BaseException:
        tmp.unlink(missing_ok=True)
        raise
    finally:
        plt.close(fig)


def summarize(trials_csv: Path, out_dir: Path, *, plot: bool = True, repo: Path = REPO) -> dict:
    """Verify ``trials_csv``, write summary artifacts to ``out_dir``, return the summary."""
    rows = load_trials(trials_csv)
    digests = verify_trials(rows)

    try:
        py_times = [float(row["python_seconds"]) for row in rows]
        rs_times = [float(row["rust_cli_seconds"]) for row in rows]
        left_rows = int(rows[0]["left_rows"])
        right_rows = int(rows[0]["right_rows"])
        inner_join_rows = int(rows[0]["inner_join_rows"])
    except ValueError as error:
        raise TrialVerificationError(f"trials CSV contains a non-numeric field: {error}") from error
    for label, values in (("python_seconds", py_times), ("rust_cli_seconds", rs_times)):
        if any(not math.isfinite(value) or value <= 0 for value in values):
            raise TrialVerificationError(f"{label} values must be finite and positive")
    if left_rows < 1 or right_rows < 1:
        raise TrialVerificationError("workload row counts must be positive")

    py_s = _timing_stats(py_times)
    rs_s = _timing_stats(rs_times)
    if rs_s["median_s"] <= 0:
        raise TrialVerificationError("rust median time must be positive")
    speedup = round(py_s["median_s"] / rs_s["median_s"], 2)

    binary = repo / "rust" / "target" / "release" / ("organon.exe" if os.name == "nt" else "organon")
    binary_sha = hashlib.sha256(binary.read_bytes()).hexdigest() if binary.is_file() else None

    code_pin = {}
    for rel in CODE_PIN_FILES:
        source = repo / rel
        if not source.is_file():
            raise FileNotFoundError(f"code pin source missing from repository: {rel}")
        code_pin[rel] = hashlib.sha256(source.read_bytes()).hexdigest()

    try:
        proc = subprocess.run(
            ["rustc", "--version"], capture_output=True, text=True, timeout=15, check=False
        )
        rustc = proc.stdout.strip() if proc.returncode == 0 else "unavailable"
    except (OSError, subprocess.SubprocessError):
        rustc = "unavailable"

    summary = {
        "workload": {
            "left_rows": left_rows,
            "right_rows": right_rows,
            "join_columns": "id",
            "missing_marker": "NA",
        },
        "repetitions": len(rows),
        "python_reference": py_s,
        "rust_cli_subprocess": rs_s,
        "median_speedup": speedup,
        "exact_result_match_all": True,
        "receipts_identical": True,
        "input_sha256": digests["input_sha256"],
        "result_sha256": digests["result_sha256"],
        "python_result_sha256": digests["python_result_sha256"],
        "python_receipt_matches_rust": True,
        "receipt_verification": {
            "trials_checked": len(rows),
            "distinct_input_sha256": 1,
            "distinct_result_sha256": 1,
            "distinct_python_result_sha256": 1,
            "result_digest_short": digests["result_sha256"][:12],
            "what_is_hashed": WHAT_IS_HASHED,
        },
        "inner_join_rows": inner_join_rows,
        "timing_note": (
            "Python timed in-process (interpreter already running); Rust timed as full subprocess "
            "wall time including process startup. Both engines compute identical full result "
            "dictionaries; input_sha256 and result_sha256 are identical across all recorded trials, "
            "and the Python canonical JSON recomputation of result_sha256 matches the Rust receipt."
        ),
        "binary_sha256": binary_sha,
        "code_pin": code_pin,
        "platform": {
            "system": platform.system(),
            "release": platform.release(),
            "machine": platform.machine(),
            "processor": platform.processor(),
            "python": platform.python_version(),
            "rustc": rustc,
        },
    }

    out_dir = Path(out_dir)
    atomic_write_bytes(
        out_dir / "summary.json", (json.dumps(summary, indent=2) + "\n").encode("utf-8")
    )
    buffer = io.StringIO(newline="")
    writer = csv.writer(buffer)
    writer.writerow(
        ["engine", "mode", "median_s", "iqr_s", "min_s", "max_s", "trials", "result_sha256"]
    )
    for engine, mode, stats in (
        ("python_reference", "in_process", py_s),
        ("rust_cli", "subprocess_wall", rs_s),
    ):
        writer.writerow(
            [
                engine,
                mode,
                stats["median_s"],
                stats["iqr_s"],
                stats["min_s"],
                stats["max_s"],
                len(rows),
                digests["result_sha256"],
            ]
        )
    atomic_write_bytes(out_dir / "summary.csv", buffer.getvalue().encode("utf-8"))
    if plot:
        _render_figure(out_dir, py_s, rs_s, left_rows, speedup, len(rows), digests["result_sha256"])
    return summary


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument(
        "--trials-csv",
        type=Path,
        default=REPO / "benchmarks" / "results" / "trials.csv",
        help="Recorded trial rows with receipt columns (default: benchmarks/results/trials.csv).",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=REPO / "benchmarks" / "results",
        help="Directory for summary.json, summary.csv and the figure (default: benchmarks/results).",
    )
    parser.add_argument("--no-plot", action="store_true", help="Skip rendering table_probe_speedup.png.")
    args = parser.parse_args(argv)
    try:
        summary = summarize(args.trials_csv, args.out_dir, plot=not args.no_plot)
    except (ValueError, OSError) as error:
        print(f"summarize_table_probe: {error}", file=sys.stderr)
        return 1
    print(
        json.dumps(
            {
                "median_python_s": summary["python_reference"]["median_s"],
                "median_rust_s": summary["rust_cli_subprocess"]["median_s"],
                "speedup": summary["median_speedup"],
                "result_sha256": summary["result_sha256"],
            }
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

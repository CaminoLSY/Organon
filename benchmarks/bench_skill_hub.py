"""Receipt/fingerprint-verified benchmark for Organon Skill Hub and exporters.

Measures real end-to-end CLI wall times (process start-up included in the CLI numbers) on a
fresh public demo workspace per trial:

1. `hub matrix` full scan (hashing, link topology resolution, static audits).
2. `hub plan` + `hub apply` + `hub undo` switching cycle on a fresh target copy, asserting
   `undo` restores the pre-apply target skill-tree digest byte-for-byte.
3. `export --format skill_zip` and `plugin_zip`, asserting deterministic byte-identical ZIPs
   across repeated runs, valid `zipfile.testzip()` archives and `<name>/SKILL.md` root layout.

Writes an atomically-published JSON summary only when every verification check passes.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def tree_digest(root: Path, exclude_names: set[str]) -> str:
    h = hashlib.sha256()
    for p in sorted(root.rglob("*"), key=lambda x: x.as_posix()):
        rel = p.relative_to(root).as_posix()
        if any(part in exclude_names or part.startswith(".organon") for part in Path(rel).parts):
            continue
        if p.is_symlink() or (os.lstat(p).st_file_attributes & 0x400 if os.name == "nt" else False):
            h.update(f"L {rel}\n".encode())
        elif p.is_file():
            h.update(f"F {rel} {sha256_file(p)}\n".encode())
    return h.hexdigest()


def run_cli(binary: Path, args: list[str]) -> tuple[dict, float]:
    t0 = time.perf_counter()
    proc = subprocess.run(
        [str(binary), *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
        timeout=120,
    )
    elapsed = time.perf_counter() - t0
    if proc.returncode != 0:
        raise RuntimeError(f"organon {' '.join(args[:2])} failed ({proc.returncode}): {proc.stderr[-600:]}")
    try:
        return json.loads(proc.stdout), elapsed
    except json.JSONDecodeError as exc:
        raise RuntimeError(f"organon output not JSON: {proc.stdout[:300]}") from exc


def run_script(out: Path) -> dict:
    script = REPOSITORY / "scripts" / "make_demo_workspace.py"
    proc = subprocess.run(
        [sys.executable, str(script), "--out", str(out)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
        timeout=120,
    )
    return json.loads(proc.stdout)


def default_binary() -> Path:
    env_bin = os.environ.get("ORGANON_BIN")
    if env_bin:
        return Path(env_bin)
    name = "organon.exe" if os.name == "nt" else "organon"
    return REPOSITORY / "rust" / "target" / "release" / name


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", type=Path, default=default_binary())
    parser.add_argument("--trials", type=int, default=7)
    parser.add_argument("--out", type=Path, default=REPOSITORY / "benchmarks" / "results" / "skill_hub_summary.json")
    args = parser.parse_args()

    binary = args.binary.resolve()
    if not binary.is_file():
        raise SystemExit(f"binary not found: {binary}")

    matrix_times: list[float] = []
    plan_times: list[float] = []
    apply_times: list[float] = []
    undo_times: list[float] = []
    skill_zip_times: list[float] = []
    plugin_zip_times: list[float] = []
    undo_exact = 0

    with tempfile.TemporaryDirectory(prefix="organon-hub-bench-") as td:
        base = Path(td)
        demo = base / "demo"
        info = run_script(demo)
        lib = Path(info["library_dir"])
        common = [
            "--library",
            str(lib),
            "--workspace",
            str(demo),
        ]

        # 1. Matrix scans (warm OS cache, measured across separate CLI invocations).
        for _ in range(args.trials):
            m, dt = run_cli(binary, ["hub", "matrix", *common])
            assert m["summary"]["library_count"] == info["library_count"], m.get("summary")
            matrix_times.append(dt)

        # 2. Switch cycle on fresh isolated copies so each trial starts identically.
        for i in range(args.trials):
            ws = base / f"switch-{i}"
            sinfo = run_script(ws)
            target_dir = ws / "bench-targets" / "bench"
            target_dir.mkdir(parents=True, exist_ok=True)
            # Pre-seed one skill so plan has both update/add semantics.
            shutil.copytree(lib / "code-review", target_dir / "code-review")
            pre_digest = tree_digest(target_dir, set())
            skills_csv = "code-review,pytest-runner,sql-audit,csv-cleaning,data-viz-spec"
            sel = [
                "--library",
                str(sinfo["library_dir"]),
                "--workspace",
                str(ws),
                "--target",
                "bench",
                "--target-dirs",
                str(target_dir),
                "--skills",
                skills_csv,
            ]
            plan, t_plan = run_cli(binary, ["hub", "plan", *sel])
            assert plan["plan_id"] and len(plan["plan_id"]) == 64, plan.keys()
            ap, t_apply = run_cli(
                binary,
                [
                    "hub",
                    "apply",
                    *sel,
                    "--expected-plan-id",
                    plan["plan_id"],
                    "--allow-dir",
                    str(ws),
                ],
            )
            assert "txn_id" in ap, ap
            un, t_undo = run_cli(
                binary,
                [
                    "hub",
                    "undo",
                    "--txn",
                    ap["txn_id"],
                    "--library",
                    str(sinfo["library_dir"]),
                    "--workspace",
                    str(ws),
                    "--allow-dir",
                    str(ws),
                ],
            )
            post_digest = tree_digest(target_dir, set())
            if un.get("undone") is True and post_digest == pre_digest:
                undo_exact += 1
            plan_times.append(t_plan)
            apply_times.append(t_apply)
            undo_times.append(t_undo)

        # 3. Export determinism and archive integrity across all trials.
        ref_hashes: dict[str, str] | None = None
        for trial in range(args.trials):
            out_dir = base / f"exp_{trial}"
            _, dt_sz = run_cli(
                binary,
                [
                    "export",
                    "--format",
                    "skill_zip",
                    "--library",
                    str(lib),
                    "--workspace",
                    str(demo),
                    "--out-dir",
                    str(out_dir),
                    "--skills",
                    "code-review,pytest-runner,sql-audit,csv-cleaning",
                    "--allow-partial",
                ],
            )
            skill_zip_times.append(dt_sz)
            _, dt_pz = run_cli(
                binary,
                [
                    "export",
                    "--format",
                    "plugin_zip",
                    "--library",
                    str(lib),
                    "--workspace",
                    str(demo),
                    "--out-dir",
                    str(out_dir),
                    "--plugin-name",
                    "demo-bundle",
                    "--skills",
                    "code-review,pytest-runner,sql-audit,csv-cleaning",
                    "--allow-partial",
                ],
            )
            plugin_zip_times.append(dt_pz)

            zips = sorted(out_dir.glob("*.zip"))
            assert len(zips) == 5, [z.name for z in zips]
            cur_hashes = {z.name: sha256_file(z) for z in zips}
            for z in zips:
                with zipfile.ZipFile(z) as zf:
                    assert zf.testzip() is None, f"corrupt zip member in {z.name}"
                    names = zf.namelist()
                    if z.name == "demo-bundle.zip":
                        assert ".claude-plugin/plugin.json" in names, names
                        assert "README.md" in names, names
                    else:
                        assert f"{z.stem}/SKILL.md" in names, names
            if ref_hashes is None:
                ref_hashes = cur_hashes
            elif cur_hashes != ref_hashes:
                raise SystemExit(f"non-deterministic zip output on trial {trial}")

    code_pins = {}
    pin_candidates = [
        "benchmarks/bench_skill_hub.py",
        "scripts/make_demo_workspace.py",
        "rust/Cargo.lock",
        "rust/src/hub/mod.rs",
        "rust/src/hub/plan.rs",
        "rust/src/compiler/mod.rs",
        "rust/src/compiler/exporters.rs",
        "rust/src/compiler/zip_store.rs",
    ]
    for rel in pin_candidates:
        p = REPOSITORY / rel
        if p.is_file():
            code_pins[rel] = sha256_file(p)

    def stats(vals: list[float]) -> dict:
        return {
            "median_s": round(statistics.median(vals), 6),
            "min_s": round(min(vals), 6),
            "max_s": round(max(vals), 6),
        }

    summary = {
        "schema": "organon.skill-hub-bench.v1",
        "verified": (
            undo_exact == args.trials and len(matrix_times) == args.trials
        ),
        "binary_sha256": sha256_file(binary),
        "workload": {
            "library_skills": info["library_count"],
            "demo_targets": info["target_count"],
            "switch_skills_per_cycle": 5,
            "switch_trial_isolation": "fresh workspace and target copy per trial",
        },
        "environment": {
            "os": platform.platform(),
            "machine": platform.machine(),
            "python": platform.python_version(),
            "note": "CLI subprocess wall times include process start-up and JSON serialization.",
        },
        "trials": args.trials,
        "matrix_scan": stats(matrix_times),
        "switch_plan": stats(plan_times),
        "switch_apply": stats(apply_times),
        "switch_undo": stats(undo_times),
        "export_skill_zip_4": stats(skill_zip_times),
        "export_plugin_zip_4": stats(plugin_zip_times),
        "verification": {
            "undo_restores_exact_tree_count": undo_exact,
            "deterministic_zip_and_testzip_trials": args.trials,
        },
        "code_pin": code_pins,
    }
    if not summary["verified"]:
        raise SystemExit(f"verification failed; refusing to write summary: {summary['verification']}")

    args.out.parent.mkdir(parents=True, exist_ok=True)
    tmp = args.out.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")
    os.replace(tmp, args.out)
    print(json.dumps(summary, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()

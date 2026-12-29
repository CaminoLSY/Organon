"""A/B engine-scaling benchmark for matrix, detail, editor read/save and plan on a heavy library.

Compares two Organon release binaries on an identical layered-skill fixture
(120 skills in 3 packs x 8 local targets with junction-shared directories,
cross-target symlink farms and real copy installs):

1. Measures CLI `hub matrix` subprocess wall time and HTTP API round-trip times
   (against `organon ui` with a per-run auth token).
2. Asserts byte-for-byte JSON equality of read-only `/api/matrix`,
   `/api/skill-detail` and `/api/skills/read` responses between the two binaries,
   so performance changes are proven not to alter API semantics.

Writes `benchmarks/results/perf_engine_comparison.json` only when all checks pass.
"""
from __future__ import annotations

import argparse
import http.client
import json
import os
import queue
import shutil
import statistics
import subprocess
import tempfile
import threading
import time
from pathlib import Path
from urllib.parse import urlsplit

REPOSITORY = Path(__file__).resolve().parents[1]
DOMAINS = [
    ("audit", "ssh certificate chains"), ("normalize", "tabular csv schemas"), ("trace", "sql deadlock graphs"),
    ("draft", "release changelog notes"), ("calibrate", "bayesian prior intervals"), ("lint", "docker image layers"),
    ("profile", "heap memory allocations"), ("verify", "latex bibliography citations"), ("parse", "nginx access logs"),
    ("model", "monte carlo drawdown paths"), ("reconcile", "ledger balance entries"), ("encode", "av1 video keyframes"),
    ("translate", "german legal clauses"), ("annotate", "microscopy cell contours"), ("compile", "sql query plans"),
    ("benchmark", "redis pipeline latency"), ("inspect", "tls handshake captures"), ("simulate", "thermal dissipation grids"),
    ("extract", "invoice line totals"), ("schedule", "airflow dag dependencies"), ("compress", "parquet column chunks"),
    ("classify", "ecg heartbeat segments"), ("summarize", "patent prior art claims"), ("rewrite", "bash completion scripts"),
    ("estimate", "bayesian survival curves"), ("validate", "protobuf schema migrations"), ("decompose", "fourier spectral peaks"),
    ("diagnose", "kernel page faults"), ("forecast", "electricity spot prices"), ("render", "vector icon glyphs"),
    ("segment", "satellite cloud masks"), ("index", "lexical inverted postings"), ("optimize", "cuda kernel tiling"),
    ("transcribe", "mandarin audio segments"), ("synthesize", "controlled speech prosody"), ("align", "genome read contigs"),
    ("quantify", "spectroscopy absorbance bands"), ("simulate", "agent queue bottlenecks"), ("clean", "geospatial polygon rings"),
    ("verify", "zero knowledge proofs"),
]


def is_link_entry(path: Path) -> bool:
    if path.is_symlink():
        return True
    return os.name == "nt" and bool(os.lstat(path).st_file_attributes & 0x400)


def remove_tree_no_traverse(root: Path) -> None:
    if not root.exists():
        return
    for dirpath, dirnames, filenames in os.walk(root, topdown=True, followlinks=False):
        base = Path(dirpath)
        keep_dirs = []
        for d in dirnames:
            p = base / d
            if is_link_entry(p):
                p.unlink() if p.is_symlink() else subprocess.run(
                    ["cmd", "/c", "rmdir", str(p)], check=False, capture_output=True
                )
            else:
                keep_dirs.append(d)
        dirnames[:] = keep_dirs
    shutil.rmtree(root, ignore_errors=True)


def link_dir(src: Path, dst: Path) -> None:
    try:
        os.symlink(str(src), str(dst), target_is_directory=True)
        return
    except OSError:
        pass
    subprocess.run(["cmd", "/c", "mklink", "/J", str(dst), str(src)], check=True, capture_output=True)


def build_fixture(root: Path) -> tuple[Path, Path]:
    remove_tree_no_traverse(root)
    root.mkdir(parents=True)
    lib = root / "library"
    packs = ["pack-a", "pack-b", "pack-c"]
    skill_dirs: list[Path] = []
    for i in range(120):
        d1 = DOMAINS[(i * 7) % len(DOMAINS)]
        d2 = DOMAINS[(i * 13 + 5) % len(DOMAINS)]
        sdir = lib / packs[i % 3] / f"skill-{i:03d}"
        (sdir / "references").mkdir(parents=True)
        (sdir / "scripts").mkdir(parents=True)
        desc = f"Specialist workflow {i:03d} to {d1[0]} {d1[1]} alongside {d2[0]} checks on {d2[1]}"
        body = (
            f'---\nname: skill-{i:03d}\ndescription: "{desc}"\n---\n\n'
            f"# Procedure {i:03d}\n\n"
            + "\n".join(
                f"{k}. Inspect {d1[1].split()[k % len(d1[1].split())]} with checksum verification and record notes."
                for k in range(1, 13)
            )
            + "\n\nRun `python scripts/helper.py` for JSON output.\n"
        )
        (sdir / "SKILL.md").write_text(body, encoding="utf-8")
        pad = "Reference rules, worked examples and edge-case caveats for this workflow. " * 140
        (sdir / "references" / "guide.md").write_text(f"# Guide {i}\n\n{pad}\n", encoding="utf-8")
        (sdir / "references" / "edge-cases.md").write_text(f"# Edge cases {i}\n\n{pad}\n", encoding="utf-8")
        (sdir / "scripts" / "helper.py").write_text(
            f"import json\n\ndef run(value):\n    return {{'skill': {i}, 'value': value}}\n\n" + "# padding\n" * 60,
            encoding="utf-8",
        )
        skill_dirs.append(sdir)

    troot = root / "targets"
    troot.mkdir()
    shared_dir = troot / "shared_agents"
    shared_dir.mkdir()
    link_dir(shared_dir, troot / "claude_link")
    specs = [
        ("claude", "Claude Code", "claude", troot / "claude_link"),
        ("agents", ".agents (shared)", "agents", shared_dir),
        ("codex", "Codex", "codex", troot / "codex"),
        ("opencode", "OpenCode", "opencode", troot / "opencode"),
        ("gemini", "Gemini CLI", "gemini", troot / "gemini"),
        ("custom1", "Custom A", "custom", troot / "custom_a"),
        ("custom2", "Custom B", "custom", troot / "custom_b"),
        ("custom3", "Custom C", "custom", troot / "custom_c"),
    ]

    def populate(dir_path: Path, links: range | list[int], copies: range | list[int]) -> None:
        dir_path.mkdir(parents=True, exist_ok=True)
        for idx in links:
            link_dir(skill_dirs[idx], dir_path / f"skill-{idx:03d}")
        for idx in copies:
            shutil.copytree(
                skill_dirs[idx],
                dir_path / f"skill-{idx:03d}",
                ignore=shutil.ignore_patterns("__pycache__"),
            )

    populate(shared_dir, range(40), range(40, 60))
    populate(troot / "codex", range(40), range(60, 80))
    populate(troot / "opencode", range(10, 50), range(80, 100))
    populate(troot / "gemini", [], range(50))
    populate(troot / "custom_a", range(30), range(90, 110))
    populate(troot / "custom_b", range(5, 35), [])
    populate(troot / "custom_c", [], range(100, 120))

    org = root / ".organon"
    org.mkdir(exist_ok=True)
    doc = {
        "targets": [
            {"id": tid, "label": lbl, "kind": kind, "skills_dir": str(sp), "cloud": False}
            for tid, lbl, kind, sp in specs
        ]
    }
    (org / "targets.json").write_text(json.dumps(doc, indent=2), encoding="utf-8")
    return lib, root


def start_ui(binary: Path, lib: Path, ws: Path, token: str) -> tuple[subprocess.Popen, int]:
    proc = subprocess.Popen(
        [
            str(binary), "ui", "--library", str(lib), "--workspace", str(ws),
            "--allow-dir", str(ws), "--port", "0", "--no-open", "--token", token,
        ],
        cwd=str(ws),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    q: queue.Queue[str] = queue.Queue()

    def reader() -> None:
        assert proc.stderr is not None
        for line in proc.stderr:
            if line.startswith("ORGANON_UI_URL="):
                q.put(line.strip())

    threading.Thread(target=reader, daemon=True).start()
    url = q.get(timeout=40).split("=", 1)[1]
    port = urlsplit(url).port
    assert port is not None
    return proc, port


def http_json(port: int, token: str, method: str, path: str, body: dict | None = None):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=120)
    headers = {"X-Organon-Token": token}
    data = None
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        headers["Content-Type"] = "application/json"
    t0 = time.perf_counter()
    conn.request(method, path, body=data, headers=headers)
    resp = conn.getresponse()
    raw = resp.read()
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    conn.close()
    if resp.status != 200:
        raise RuntimeError(f"{method} {path} -> {resp.status}: {raw[:300]!r}")
    return json.loads(raw.decode("utf-8")), elapsed_ms


def summarize(vals: list[float]) -> dict:
    return {
        "median_ms": round(statistics.median(vals), 2),
        "min_ms": round(min(vals), 2),
        "max_ms": round(max(vals), 2),
    }


def measure(binary: Path, root: Path, trials: int, token: str) -> dict:
    lib, ws = build_fixture(root)
    cli_t: list[float] = []
    for _ in range(trials):
        t0 = time.perf_counter()
        proc = subprocess.run(
            [str(binary), "hub", "matrix", "--library", str(lib), "--workspace", str(ws)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=120,
            check=True,
        )
        cli_t.append((time.perf_counter() - t0) * 1000.0)
        json.loads(proc.stdout)

    server, port = start_ui(binary, lib, ws, token)
    try:
        m_ref, _ = http_json(port, token, "GET", "/api/matrix")
        sd_ref, _ = http_json(port, token, "POST", "/api/skill-detail", {"name": "skill-042"})
        rp_ref, _ = http_json(port, token, "POST", "/api/skills/read", {"name": "skill-042"})

        series: dict[str, list[float]] = {k: [] for k in ("matrix", "detail", "read", "save", "plan")}
        for _ in range(3):
            http_json(port, token, "GET", "/api/matrix")
            http_json(port, token, "POST", "/api/skill-detail", {"name": "skill-042"})

        snap = rp_ref["snapshot"]
        for i in range(trials):
            _, dt = http_json(port, token, "GET", "/api/matrix")
            series["matrix"].append(dt)
            _, dt = http_json(port, token, "POST", "/api/skill-detail", {"name": "skill-042"})
            series["detail"].append(dt)
            _, dt = http_json(port, token, "POST", "/api/skills/read", {"name": "skill-042"})
            series["read"].append(dt)
            saved, dt = http_json(
                port,
                token,
                "POST",
                "/api/skills/save",
                {
                    "name": "skill-042",
                    "expected_snapshot": snap,
                    "description": rp_ref["description"],
                    "body": rp_ref["body"] + f"\nBenchmark edit {i}.\n",
                },
            )
            if saved.get("saved") is not True:
                raise RuntimeError("skills/save did not report saved=true")
            snap = saved["snapshot"]
            series["save"].append(dt)
            _, dt = http_json(
                port,
                token,
                "POST",
                "/api/plan",
                {
                    "changes": [
                        {"target_id": "claude", "add_skills": ["skill-090"], "remove_skills": ["skill-005"], "link_mode": "auto"},
                        {"target_id": "codex", "add_skills": ["skill-091", "skill-092"], "update_skills": ["skill-060"], "link_mode": "auto"},
                        {"target_id": "opencode", "add_skills": ["skill-093"], "remove_skills": ["skill-015"], "link_mode": "auto"},
                        {"target_id": "gemini", "update_skills": ["skill-010"], "link_mode": "auto"},
                    ]
                },
            )
            series["plan"].append(dt)

        return {
            "cli_matrix": summarize(cli_t),
            "http": {k: summarize(v) for k, v in series.items()},
            "snapshots": {"matrix": m_ref, "skill_detail": sd_ref, "skills_read": rp_ref},
            "conflicts_count": len(m_ref.get("conflicts", [])),
        }
    finally:
        if server.poll() is None:
            server.kill()
            server.wait(timeout=10)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", type=Path, required=True, help="baseline organon binary")
    parser.add_argument("--binary", type=Path, required=True, help="optimized organon binary")
    parser.add_argument("--trials", type=int, default=11)
    parser.add_argument(
        "--out",
        type=Path,
        default=REPOSITORY / "benchmarks" / "results" / "perf_engine_comparison.json",
    )
    args = parser.parse_args()

    fixture_root = Path(tempfile.gettempdir()) / "organon-perf-scaling-fixture"
    token = os.urandom(24).hex()
    try:
        base_res = measure(args.baseline, fixture_root, args.trials, token)
        opt_res = measure(args.binary, fixture_root, args.trials, token)
    finally:
        remove_tree_no_traverse(fixture_root)

    for key in ("matrix", "skill_detail", "skills_read"):
        if base_res["snapshots"][key] != opt_res["snapshots"][key]:
            raise SystemExit(f"refusing to write summary: read-only {key} changed between binaries")

    out = {
        "workload": "120 layered skills (3 packs) x 8 local targets (junction-shared claude/agents, cross-target symlink farms, real copies); diverse descriptions",
        "trials": args.trials,
        "conflicts_count": base_res["conflicts_count"],
        "read_only_json_identical": True,
        "notes": "HTTP timings are round-trip against a local `organon ui` server (process startup excluded); CLI timings include process startup. Save mutates one skill per trial.",
        "baseline": {
            "cli_matrix": base_res["cli_matrix"],
            "http": base_res["http"],
        },
        "optimized": {
            "cli_matrix": opt_res["cli_matrix"],
            "http": opt_res["http"],
        },
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    tmp = args.out.with_suffix(".tmp")
    tmp.write_text(json.dumps(out, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")
    tmp.replace(args.out)
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()

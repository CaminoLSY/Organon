"""Build a self-contained public demo workspace for Organon Skill Hub screenshots and walkthroughs.

Creates only generic developer/research fixture skills (no private data) and wires them across
seven simulated harness targets, including a real directory junction (Claude -> shared .agents
folder), per-skill links, real copies, one drifted skill, one broken link, unmanaged local-only
skills, and two cloud export staging mirrors.

Usage:
    python scripts/make_demo_workspace.py --out ./demo-workspace
    ./rust/target/release/organon ui --library ./demo-workspace/library --workspace ./demo-workspace
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import stat
import subprocess
import sys
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]
REPARSE_FLAG = getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x400)

SKILLS = [
    (
        "code-review",
        "Inspect diffs for correctness bugs, missing edge cases and unclear error handling.",
        [
            "Read the diff hunks in order and group findings by file and line.",
            "Prioritize logic errors, boundary conditions and unhandled failure modes.",
            "Separate blocking defects from optional style preferences.",
            "For each finding state the trigger condition and a minimal fix sketch.",
            "Finish with a short checklist of tests that would catch each defect.",
        ],
        False,
        True,
        "python",
    ),
    (
        "git-workflow",
        "Plan safe commits, branch cleanup, worktree layouts and rebase recovery steps.",
        [
            "Inspect working tree state and untracked paths before proposing any git command.",
            "Keep commits scoped to one logical change with imperative subject lines.",
            "Prefer non-destructive recovery via reflog and new branches over hard resets.",
            "Document exact commands to undo each proposed history edit.",
            "Never suggest force-pushing to shared branches without an explicit lease.",
        ],
        False,
        False,
        "python",
    ),
    (
        "pytest-runner",
        "Triage failing Python test suites and isolate minimal reproducing cases.",
        [
            "Run the narrowest failing test file first and capture the shortest traceback.",
            "Classify failures into assertion bugs, fixture setup errors or environment issues.",
            "Use temporary directories and isolated fixtures so tests never touch user data.",
            "Verify the fix by rerunning the single test and then its enclosing module.",
            "Record seed values and environment versions for intermittent failures.",
        ],
        True,
        False,
        "python",
    ),
    (
        "sql-audit",
        "Review SQL queries for join fan-out, null semantics and missing index opportunities.",
        [
            "Identify join keys and cardinality assumptions before reading filter clauses.",
            "Check whether LEFT JOIN conditions placed in WHERE accidentally drop rows.",
            "Trace NULL propagation through aggregates and NOT IN subqueries.",
            "Propose query rewrites and candidate indexes with expected selectivity notes.",
            "Estimate row counts from small representative samples rather than full scans.",
        ],
        False,
        True,
        "python",
    ),
    (
        "csv-cleaning",
        "Normalize messy tabular exports while preserving row provenance and type fidelity.",
        [
            "Profile delimiter, quoting, encoding and header duplicates on a small sample.",
            "Normalize missing-value markers explicitly and count replacements per column.",
            "Keep original row identifiers so cleaned tables join back to raw exports.",
            "Write cleaned output atomically to a new file rather than overwriting raw input.",
            "Summarize type conversions and rows dropped with exact counts.",
        ],
        True,
        False,
        "python",
    ),
    (
        "latex-format",
        "Prepare manuscript LaTeX tables, math macros and bibliography keys consistently.",
        [
            "Standardize table column alignment and significant figures across numeric cells.",
            "Check that every citation key appears in the bibliography file exactly once.",
            "Replace hand-tuned spacing with semantic commands defined in one preamble block.",
            "Keep macros readable and document any nonstandard package dependencies.",
            "List packages required by new commands so collaborators can compile offline.",
        ],
        False,
        True,
        "python",
    ),
    (
        "bench-compare",
        "Compare benchmark runs fairly with matched baselines, variance and hardware notes.",
        [
            "Verify baseline and candidate measure identical workloads and output scopes.",
            "Report median and spread across repeated trials instead of a single lucky run.",
            "Record CPU model, core count, memory and software versions alongside timings.",
            "Separate warm-cache device-resident numbers from end-to-end wall-clock timings.",
            "Flag cross-scope comparisons explicitly rather than computing misleading ratios.",
        ],
        False,
        False,
        "python",
    ),
    (
        "api-design",
        "Design HTTP and JSON interfaces with predictable errors, pagination and versioning.",
        [
            "Model resources with clear nouns and idempotent read endpoints.",
            "Define a uniform error envelope containing machine code and human message.",
            "Specify cursor pagination semantics and maximum page size bounds.",
            "Document backward-compatible evolution rules for additive schema fields.",
            "List rate-limit and timeout expectations for every external dependency.",
        ],
        False,
        False,
        "python",
    ),
    (
        "refactor-plan",
        "Break large code cleanups into small behavior-preserving, reviewable steps.",
        [
            "Map call sites of the symbol being changed before touching implementation code.",
            "Extract pure helper functions first and keep behavior identical at each commit.",
            "Add characterization tests around tricky branches before restructuring them.",
            "Sequence mechanical renames separately from logic rewrites for easier review.",
            "Keep a rollback checkpoint after every independently compilable stage.",
        ],
        False,
        False,
        "python",
    ),
    (
        "doc-summarize",
        "Distill long technical documents into decisions, evidence and open questions.",
        [
            "Separate stated facts from author opinions and inferred conclusions.",
            "Extract concrete numbers, units, dates and named entities with section pointers.",
            "List assumptions that must hold for the main recommendation to work.",
            "Collect unresolved questions into a short action list with suggested owners.",
            "Keep the summary shorter than one page unless detail is explicitly requested.",
        ],
        False,
        True,
        "python",
    ),
    (
        "changelog-write",
        "Draft release notes grouped by user-visible additions, fixes and breaking changes.",
        [
            "Group entries into Added, Changed, Fixed and Removed sections.",
            "Write each entry from the user perspective with the affected surface named.",
            "Mark breaking changes clearly and give the exact migration step.",
            "Link pull request or issue numbers when available in commit subjects.",
            "Avoid internal refactor noise that does not change observable behavior.",
        ],
        False,
        False,
        "python",
    ),
    (
        "security-check",
        "Audit scripts and configs for shell injection, path traversal and secret leaks.",
        [
            "Flag string-concatenated shell invocations and unquoted variable expansions.",
            "Check filesystem paths derived from user input for traversal segments.",
            "Scan for hardcoded tokens, private keys or credentials committed by accident.",
            "Verify network clients enforce TLS verification and explicit timeouts.",
            "Recommend least-privilege permissions for temporary files and directories.",
        ],
        True,
        True,
        "python",
    ),
    (
        "data-viz-spec",
        "Specify charts with explicit encodings, uncertainty intervals and accessible palettes.",
        [
            "Choose mark types that match the data semantics of comparison, trend or part-to-whole.",
            "Label axes with units and state baseline choices directly on the figure.",
            "Show confidence intervals or replicate spread when plotting aggregate metrics.",
            "Use colorblind-safe palettes and sufficient contrast between series.",
            "Include a caption stating sample size, filters and aggregation method.",
        ],
        False,
        False,
        "python",
    ),
    (
        "shell-hygiene",
        "Write portable POSIX shell snippets with strict flags and cleanup traps.",
        [
            "Start scripts with set -eu and avoid pipelines that hide intermediate failures.",
            "Quote all expansions and use arrays or positional parameters for file lists.",
            "Register cleanup traps for temporary directories on exit and signals.",
            "Avoid bashisms when the script declares a POSIX sh interpreter.",
            "Test destructive operations in dry-run mode before enabling live flags.",
        ],
        True,
        False,
        "shell",
    ),
]

UNMANAGED_SKILLS = [
    (
        "scratchpad-local",
        "Personal scratchpad helper installed only on this harness target.",
        "Keep temporary scratch notes organized by topic and date.",
    ),
    (
        "hardware-notes",
        "Local machine notes stored directly on one harness.",
        "Summarize local GPU, driver and disk capacity constraints.",
    ),
]


def is_link_entry(path: Path) -> bool:
    """True for POSIX symlinks, Windows symlinks and Windows directory junctions (via lstat)."""
    try:
        st = path.lstat()
    except FileNotFoundError:
        return False
    if stat.S_ISLNK(st.st_mode):
        return True
    attrs = getattr(st, "st_file_attributes", 0)
    return bool(attrs & REPARSE_FLAG)


def lexists(path: Path) -> bool:
    return path.exists() or is_link_entry(path)


def unlink_entry_only(path: Path) -> None:
    """Remove only the link reparse point itself — never follow into its target."""
    if not is_link_entry(path):
        raise ValueError(f"refusing unlink-only on non-link path: {path.name}")
    try:
        os.rmdir(path)
    except OSError:
        path.unlink()


def rmtree_links_first(root: Path) -> None:
    """Delete a directory tree after removing every junction/symlink reparse point without following."""
    if not lexists(root):
        return
    if is_link_entry(root):
        unlink_entry_only(root)
        return
    for dirpath, dirnames, filenames in os.walk(root, topdown=False):
        for fname in filenames:
            p = Path(dirpath) / fname
            if is_link_entry(p):
                unlink_entry_only(p)
            else:
                p.unlink()
        for dname in dirnames:
            p = Path(dirpath) / dname
            if is_link_entry(p):
                unlink_entry_only(p)
            elif p.exists() and not any(p.iterdir()):
                p.rmdir()
    # Remaining tree contains only real non-empty directories or already-removed leaves.
    shutil.rmtree(root, ignore_errors=True)


def skill_markdown(name: str, desc: str, lines: list[str], extra_note: str = "") -> str:
    body = "\n".join(f"{i}. {line}" for i, line in enumerate(lines, 1))
    text = f'---\nname: {name}\ndescription: "{desc}"\n---\n\n# {name}\n\n{body}\n'
    if extra_note:
        text += f"\n{extra_note}\n"
    return text


def make_skill_dir(
    base: Path,
    name: str,
    desc: str,
    lines: list[str],
    has_script: bool,
    has_ref: bool,
    kind: str = "python",
    license_bytes: bytes = b"",
) -> None:
    d = base / name
    d.mkdir(parents=True, exist_ok=True)
    note = ""
    if has_script:
        (d / "scripts").mkdir(exist_ok=True)
        if kind == "shell":
            (d / "scripts" / "lint.sh").write_text(
                '#!/bin/sh\nset -eu\nprintf \'{"shell_ok":true}\\n\'\n', encoding="utf-8"
            )
            note = "Run `sh scripts/lint.sh` to check shell syntax conventions."
        else:
            script_name = f"{name.replace('-', '_')}.py"
            (d / "scripts" / script_name).write_text(
                '"""Deterministic helper for demo purposes (stdlib only)."""\n'
                "import json\n\n\ndef main() -> None:\n"
                f'    print(json.dumps({{"skill": "{name}", "ok": True}}, sort_keys=True))\n\n\n'
                'if __name__ == "__main__":\n    main()\n',
                encoding="utf-8",
            )
            note = f"Optional helper: `python scripts/{script_name}` prints a deterministic JSON summary."
    if has_ref:
        (d / "references").mkdir(exist_ok=True)
        (d / "references" / "checklist.md").write_text(
            f"# {name} reference checklist\n\n"
            "- Confirm inputs and expected outputs before applying steps.\n"
            "- Record evidence paths relative to the project root.\n"
            "- Summarize remaining uncertainties explicitly.\n",
            encoding="utf-8",
        )
        note += "\n\nSee [reference checklist](references/checklist.md) for verification details."
    (d / "SKILL.md").write_text(
        skill_markdown(name, desc, lines, note), encoding="utf-8", newline="\n"
    )
    if license_bytes:
        (d / "LICENSE").write_bytes(license_bytes)


def make_link(link: Path, target: Path, stats: dict, create_missing_target: bool = False) -> str:
    """Create a directory junction/symlink at `link` pointing to `target` without touching source."""
    link.parent.mkdir(parents=True, exist_ok=True)
    if lexists(link):
        return "exists"
    if create_missing_target and not target.exists():
        target.mkdir(parents=True, exist_ok=True)
    if sys.platform == "win32":
        r = subprocess.run(
            ["cmd", "/c", "mklink", "/J", str(link), str(target)],
            capture_output=True,
            text=True,
            check=False,
        )
        if r.returncode == 0:
            stats["junctions_created"] += 1
            return "junction"
        try:
            link.symlink_to(target, target_is_directory=True)
            stats["symlinks_created"] += 1
            return "symlink"
        except OSError:
            return "failed"
    try:
        link.symlink_to(target, target_is_directory=True)
        stats["symlinks_created"] += 1
        return "symlink"
    except OSError:
        return "failed"


def copy_skill(src: Path, dst: Path) -> None:
    if lexists(dst):
        return
    shutil.copytree(src, dst)


def build_workspace(out: Path) -> dict:
    out = out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    lib = out / "library"
    lib.mkdir(exist_ok=True)
    lic_path = REPOSITORY / "LICENSE"
    lic = lic_path.read_bytes() if lic_path.is_file() else b"MIT License\n"
    (lib / "LICENSE").write_bytes(lic)

    stats = {
        "junctions_created": 0,
        "symlinks_created": 0,
        "links_failed": 0,
        "links_mode": sys.platform,
    }

    def link_or_copy(src: Path, dst: Path, missing_ok: bool = False) -> str:
        kind = make_link(dst, src, stats, create_missing_target=not missing_ok)
        if kind in ("junction", "symlink"):
            return kind
        stats["links_failed"] += 1
        if not missing_ok and not lexists(dst):
            copy_skill(src, dst)
            return "copy"
        return kind

    lib_names: list[str] = []
    for name, desc, lines, hs, hr, kind in SKILLS:
        make_skill_dir(lib, name, desc, lines, hs, hr, kind, lic)
        lib_names.append(name)

    troot = out / "targets"
    # Shared hub: .agents/skills holds real entries; Claude Code's skills dir is a junction to it.
    agents_dir = troot / "agents" / "skills"
    agents_dir.mkdir(parents=True, exist_ok=True)
    claude_link_target = troot / "claude" / "skills"
    claude_kind = "dir"
    if not lexists(claude_link_target):
        claude_kind = link_or_copy(agents_dir, claude_link_target)
        if claude_kind == "copy":
            claude_link_target.mkdir(parents=True, exist_ok=True)
        if claude_kind in ("failed", "exists"):
            claude_kind = "dir"

    # Populate .agents (and therefore Claude via junction) with 10 skills.
    for i, name in enumerate(lib_names[:10]):
        dst = agents_dir / name
        if lexists(dst):
            continue
        if i % 3 == 0:
            link_or_copy(lib / name, dst)
        else:
            copy_skill(lib / name, dst)

    # One drifted skill on the shared .agents/claude view: ensure local copy first, then modify.
    gw = agents_dir / "git-workflow"
    if is_link_entry(gw):
        unlink_entry_only(gw)
        copy_skill(lib / "git-workflow", gw)
    drift_file = gw / "SKILL.md"
    if drift_file.is_file() and (drift_file.resolve().parent != (lib / "git-workflow").resolve()):
        with drift_file.open("a", encoding="utf-8", newline="\n") as fh:
            fh.write("\nLocal harness override: prefer squash merge for single-author branches.\n")

    # Codex: per-skill links to library + some real copies + 1 unmanaged local-only skill.
    codex_dir = troot / "codex" / "skills"
    codex_dir.mkdir(parents=True, exist_ok=True)
    for i, name in enumerate(lib_names[:9]):
        dst = codex_dir / name
        if i % 4 == 1:
            copy_skill(lib / name, dst)
        else:
            link_or_copy(lib / name, dst)
    u0 = UNMANAGED_SKILLS[0]
    make_skill_dir(codex_dir, u0[0], u0[1], [u0[2]], False, False, "python", lic)

    # OpenCode: synced real copies.
    opencode_dir = troot / "opencode" / "skills"
    opencode_dir.mkdir(parents=True, exist_ok=True)
    for name in lib_names[2:10]:
        copy_skill(lib / name, opencode_dir / name)

    # Gemini CLI: links/copies, one broken link and one unmanaged local-only skill.
    gemini_dir = troot / "gemini" / "skills"
    gemini_dir.mkdir(parents=True, exist_ok=True)
    for name in lib_names[:4] + lib_names[7:10]:
        link_or_copy(lib / name, gemini_dir / name)
    broken_target = out / "nonexistent-archive" / "legacy-helper"
    link_or_copy(broken_target, gemini_dir / "legacy-helper", missing_ok=True)
    u1 = UNMANAGED_SKILLS[1]
    make_skill_dir(gemini_dir, u1[0], u1[1], [u1[2]], False, False, "python", lic)

    # Cloud export staging mirrors (status is always exported_unverified).
    claude_cloud = out / ".organon" / "cloud-exports" / "claude-web" / "skills"
    chatgpt_cloud = out / ".organon" / "cloud-exports" / "chatgpt" / "skills"
    for name in lib_names[:8]:
        copy_skill(lib / name, claude_cloud / name)
    for idx in (0, 2, 3, 5, 7, 9):
        copy_skill(lib / lib_names[idx], chatgpt_cloud / lib_names[idx])

    targets = [
        {
            "id": "claude",
            "label": "Claude Code",
            "kind": "claude",
            "skills_dir": str(claude_link_target),
            "cloud": False,
        },
        {
            "id": "agents",
            "label": ".agents (shared)",
            "kind": "agents",
            "skills_dir": str(agents_dir),
            "cloud": False,
        },
        {
            "id": "codex",
            "label": "Codex",
            "kind": "codex",
            "skills_dir": str(codex_dir),
            "cloud": False,
        },
        {
            "id": "opencode",
            "label": "OpenCode",
            "kind": "opencode",
            "skills_dir": str(opencode_dir),
            "cloud": False,
        },
        {
            "id": "gemini",
            "label": "Gemini CLI",
            "kind": "gemini",
            "skills_dir": str(gemini_dir),
            "cloud": False,
        },
        {
            "id": "claude-web",
            "label": "Claude.ai",
            "kind": "cloud_claude",
            "skills_dir": str(claude_cloud),
            "cloud": True,
        },
        {
            "id": "chatgpt",
            "label": "ChatGPT",
            "kind": "chatgpt",
            "skills_dir": str(chatgpt_cloud),
            "cloud": True,
        },
    ]
    org_dir = out / ".organon"
    org_dir.mkdir(exist_ok=True)
    (org_dir / "targets.json").write_text(
        json.dumps({"targets": targets}, indent=2) + "\n", encoding="utf-8"
    )
    collections = {
        "collections": [
            {
                "name": "Daily Coding",
                "description": "Core edit, test, review and commit loop.",
                "skills": ["code-review", "git-workflow", "pytest-runner", "refactor-plan"],
            },
            {
                "name": "Data & Research",
                "description": "Tables, SQL, charts and manuscript preparation.",
                "skills": ["sql-audit", "csv-cleaning", "data-viz-spec", "latex-format"],
            },
            {
                "name": "Minimal Bundle",
                "description": "Lowest context cost starter set.",
                "skills": ["code-review", "doc-summarize"],
            },
        ]
    }
    (org_dir / "collections.json").write_text(json.dumps(collections, indent=2) + "\n", encoding="utf-8")

    return {
        "workspace_dir": str(out),
        "library_dir": str(lib),
        "targets_file": str(org_dir / "targets.json"),
        "library_count": len(lib_names),
        "target_count": len(targets),
        "claude_skills_dir_kind": claude_kind,
        **stats,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, required=True, help="Destination workspace directory to create.")
    parser.add_argument(
        "--force",
        action="store_true",
        help="Rebuild only into a directory previously created by this script.",
    )
    args = parser.parse_args()
    marker = args.out / ".organon" / "demo-workspace.json"
    if args.out.exists() and any(args.out.iterdir()):
        if not (args.force and marker.is_file()):
            parser.error(f"{args.out} is non-empty; pass --force only for a directory previously built here")
        rmtree_links_first(args.out)
    info = build_workspace(args.out)
    marker.parent.mkdir(parents=True, exist_ok=True)
    marker.write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(info, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()

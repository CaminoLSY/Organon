# Organon · Agents

Local-first Rust CLI and MCP server for portable context handoffs, skill-package auditing, and policy-gated tool execution across agent harnesses. 跨 Agent harness 可移植上下文交接、技能包审查与策略门控执行的纯 Rust 本地工具。

![Organon architecture](assets/organon-infra-architecture.svg)

Organon is a **tool** (`organon` binary), not a skill pack. Connect it to any harness through **MCP stdio** (`organon mcp`) or run it directly as a **CLI**; prebuilt native binaries need no Python runtime. Research prompt skills are no longer bundled here (`examples/` holds small fixtures used by tests and the auditor).

## Core capabilities

| Area | What the binary does |
|---|---|
| **Cross-harness handoff** | `context-pack` packs workspace files into a byte-budgeted bundle with explicit truncation/omission accounting (`packet_id`); `handoff-create` builds a content-addressed `organon.handoff.v1` packet separating verified findings from open questions, pinning workspace artifact SHA-256 digests and linking to a parent handoff; `resume` verifies packet integrity and reports artifact drift (`clean` vs. `drifted`) before another harness continues |
| **Policy-gated runtime** | `runtime run` and `runtime session` execute only built-in tools under a policy (`allowed_tools`, `max_steps`, per-tool quotas, `allowed_path_prefixes`, `budget_bytes_max`, `on_deny`) — no shell, no network, no `root` override; `runtime-verify` checks the deterministic hash-chained trace (allowed and denied steps alike) with optional `--expected-head` anchor and `--re-execute` replay |
| **Exact & sandboxed tools** | Exact `BigRational` reliability, Holm/BH multiplicity, e-values and two-by-two bounds; streaming CSV/TSV join-cardinality audit in `O(distinct keys)` memory; every tool output carries a content-addressed SHA-256 receipt |
| **Skill-package auditor** | `skill-audit` checks `SKILL.md` frontmatter/name/folder match, local link validity and line numbers, top-level layout (`evals/` flagged), and computes a path-independent `skill_tree_sha256` — useful before publishing or moving any skill between harnesses |

## Quick start

```bash
cargo build --release --manifest-path rust/Cargo.toml

# CLI examples (paths are relative to --root sandbox)
./rust/target/release/organon context-pack --root examples --files sample-alpha/SKILL.md,sample-beta/SKILL.md --budget-bytes 2048
./rust/target/release/organon skill-audit --dir sample-alpha --root examples

# MCP stdio server (add to any MCP-capable harness config; sandbox root = ".")
# {"mcpServers": {"organon": {"command": "organon", "args": ["mcp", "--root", "."]}}}

# Policy-gated runtime: batch run and offline trace verification
./rust/target/release/organon runtime run --policy policy.json --root . --plan plan.json --out run.json
./rust/target/release/organon runtime-verify --input-json run.json
```

- MCP tools (`7`): `organon_eval_stats`, `organon_two_by_two`, `organon_table_probe`, `organon_skill_audit`, `organon_context_pack`, `organon_handoff_create`, `organon_resume`.
- `runtime` is a host-side harness driving built-in tools (`runtime run`, `runtime session` JSON-lines stdin/stdout, `runtime-verify`), exposed via CLI rather than recursive MCP calls.
- Flags, schemas, canonical byte layouts and threat model: [docs/CLI.md](docs/CLI.md).

### Agent continuity lifecycle

![Continuity lifecycle](assets/organon-continuity-flow.svg)

### Local runtime flow

![Runtime policy and trace](assets/organon-runtime-flow.svg)

## Prebuilt binaries

[GitHub Releases](https://github.com/CaminoLSY/Organon-Agents/releases) publish `organon-<target>.tar.gz` / `.zip` with per-archive `.sha256` sidecars and a consolidated `SHA256SUMS.txt`:

| Target | Runner |
|---|---|
| `x86_64-unknown-linux-gnu` | `ubuntu-latest` |
| `x86_64-pc-windows-msvc` | `windows-latest` |
| `aarch64-apple-darwin` | `macos-latest` |
| `x86_64-apple-darwin` | `macos-latest` |

```bash
sha256sum -c SHA256SUMS.txt        # Linux
shasum -a 256 -c SHA256SUMS.txt    # macOS
```

On Windows verify with `Get-FileHash <file> -Algorithm SHA256`.

## Benchmark

`table-probe` on `500,000` CSV rows (`7` receipt-verified trials; Rust and Python receipt digests asserted identical before summary is written — see [summary.json](benchmarks/results/summary.json), [trials.csv](benchmarks/results/trials.csv)):

![Table-probe benchmark](benchmarks/results/table_probe_speedup.png)

MIT License ([LICENSE](LICENSE)).

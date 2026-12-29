# Exporters and platform compatibility

The skill compiler turns a selection of library skills (a `skills` array or a saved `collection`) into portable artifacts and can publish a marketplace tree into a local Git repository. The binding JSON routes and return shapes live in [API_CONTRACT.md](API_CONTRACT.md); CLI flags live in [CLI.md](CLI.md).

Four formats are available through `POST /api/export` and `organon export --format`:

| Format | Output | Target capability class used for gating |
|---|---|---|
| `skill_zip` | One `<skill-name>.zip` per selected skill | `cloud_code_execution` |
| `plugin_zip` | One `<plugin_name>.zip` Claude-style plugin bundle | `cloud_code_execution` (plus `local_mcp_not_in_chat` when local command MCP servers are supplied) |
| `marketplace` | An `organon-marketplace/` directory with a `claude` or `codex` manifest | `cloud_code_execution`; only hard `local_path_dependency` findings gate the export |
| `markdown` | `<bundle_name>.md` plus `<bundle_name>.degradations.json` | `chat_only` |

## Deterministic ZIP archives

Every `.zip` file is produced by the pure-Rust store-mode writer in `rust/src/compiler/zip_store.rs` (no external crates):

- entries are sorted by UTF-8 name and duplicate names are rejected;
- the timestamp is fixed to 1980-01-01 00:00:00 (DOS date `33`, time `0`);
- the UTF-8 name flag (`0x0800`) is set, compression method is `0` (stored) and CRC-32 uses the IEEE 802.3 polynomial;
- local headers, central directory entries and the end-of-central-directory record are written with Unix regular-file permissions (`0100644`);
- no extra fields, comments or data descriptors are emitted, and files are published with the atomic sibling-temp-and-rename helper.

The same request therefore yields a byte-identical archive and the same SHA-256 digest on every run and platform. Archives pass `zipfile.ZipFile(path).testzip() is None` in Python. Limits: at most 65,535 entries and under 4 GiB total; both are rejected with `invalid_input`.

## Static compatibility analysis

`POST /api/compat` (and the compiler used before every export) inspects file names and the first 1 MiB of each script without executing anything. It reports three target classes for each selected skill:

- `local_harness` — the user's own machine (Claude Code, Codex CLI, or another local harness).
- `cloud_code_execution` — hosted chat products with a cloud code-execution sandbox (Claude with code execution, ChatGPT code execution).
- `chat_only` — plain text conversation without code execution.

Each class is rated `full`, `partial` or `unsupported`. The aggregate `target_classes` entry is `full` only when every selected skill is `full`, `unsupported` only when every skill is `unsupported`, and `partial` otherwise. Every limitation is listed explicitly in `degradations`; nothing is dropped silently.

| Reason code | Target class | Meaning |
|---|---|---|
| `local_path_dependency` | `local_harness`, `cloud_code_execution` | Script text embeds an absolute user-home or drive-letter path (the matched path itself is never copied into the report). |
| `platform_shell_dependency` | `local_harness` | Script requires `bash`, `sh`, `powershell` or `cmd`. |
| `external_network_dependency` | `cloud_code_execution` | Script mentions a network API (`urllib.request`, `requests.`, `curl `, `fetch(`, `http.client`, `httpx`, `aiohttp`). |
| `script_runtime_unverified_in_cloud_sandbox` | `cloud_code_execution` | Script is not a `.py` file; Python is the only pre-verified runtime. |
| `scripts_not_executable` | `chat_only` | One entry per script; chat-only hosts cannot run scripts. |
| `asset_not_inlineable` | `chat_only` | One entry per non-markdown asset (binary or other non-text file). |
| `local_mcp_not_in_chat` | `cloud_code_execution` | A supplied `.mcp.json` contains a `command`-based or `stdio` MCP server, which runs only in Claude Code and Cowork desktop, not in claude.ai chat. |

Token estimates are a rough heuristic (`SKILL.md` bytes divided by four, rounded up) and are labelled as such. The report always carries the note `"Static capability analysis — does not measure model performance."` This analysis is not a runtime sandbox verification.

## Degradation confirmation gate

When the degradations relevant to a format are non-empty and `allow_partial` is not `true`, nothing is written to disk. The call succeeds with a preview:

```json
{
  "needs_confirmation": true,
  "format": "skill_zip",
  "degradations": [
    {
      "skill": "shell-skill",
      "target_class": "cloud_code_execution",
      "item": "scripts/run.sh",
      "reason_code": "script_runtime_unverified_in_cloud_sandbox",
      "detail": "Script runtime is not verified in the cloud code-execution sandbox; Python is the only pre-verified runtime"
    }
  ],
  "summary": {"skill_count": 1, "degradation_count": 1},
  "preview": {"skill_count": 1, "degradation_count": 1},
  "import_instructions": "..."
}
```

Calling again with `"allow_partial": true` writes the bundle and returns `"needs_confirmation": false` together with the full `degradations` list. For `marketplace`, scripts and network usage do not block the export (the plugin can run locally in Claude Code); only `local_path_dependency` findings gate it, and the remaining findings are reported in `degradations` and `compatibility_notes`. For `plugin_zip` and `marketplace`, `mcp_servers` is passed through only when it is a non-empty JSON object and `include_mcp` is not `false`; secrets supplied in that object are written into the archive as given but never echoed in the returned summary.

## `skill_zip`

Each selected skill becomes `<skill-name>.zip` with entries rooted at `<skill-name>/`. The folder name is the frontmatter `name` when it is valid kebab-case, otherwise the directory name; when the two differ a warning such as `Folder name normalized to frontmatter skill name '...'` is returned. Hidden files, `__pycache__`, `.pyc`/`.pyo` files, `.DS_Store` and symlinks are skipped.

```text
sample-alpha.zip
├── sample-alpha/SKILL.md
├── sample-alpha/LICENSE
├── sample-alpha/references/guide.md
└── sample-alpha/scripts/helper.py
```

- Claude: open <https://claude.ai/plugins>, choose Plugins -> Add -> Upload plugin, and select the archive. The ZIP top-level folder must equal the skill's `name`. If skills or code execution are not enabled on your plan, check <https://claude.ai/settings/capabilities>. See <https://support.claude.com/en/articles/12512180-use-skills-in-claude>.
- ChatGPT: open <https://chatgpt.com/plugins>, go to the Skills tab, choose Add -> Upload from your computer, and select the archive. Per OpenAI's documentation, Skills uploads are offered on eligible Business, Enterprise, Healthcare and Edu workspaces, and every upload is scanned and may appear as Installed, Needs Review or Blocked. Organon cannot make an uploaded skill active. See <https://help.openai.com/en/articles/20001066-skills-in-chatgpt>.

## `plugin_zip`

`plugin_name` defaults to `organon-skill-bundle` and must be kebab-case (`[a-z0-9-]+`). `version` defaults to `0.1.0` and must be numeric `X.Y.Z`. `displayName` is derived from `display_name` or the humanized plugin name. The default description is `Bundle of N skill(s) exported by Organon`.

```text
my-bundle.zip
├── .claude-plugin/plugin.json
├── README.md
├── LICENSE
├── .mcp.json                (only when mcp_servers is supplied)
└── skills/
    └── plain-skill/
        ├── SKILL.md
        ├── LICENSE
        └── references/guide.md
```

`.claude-plugin/plugin.json` generated by Organon:

```json
{
  "name": "my-bundle",
  "displayName": "My Bundle",
  "version": "0.1.0",
  "description": "Bundle of 2 skills exported by Organon",
  "license": "MIT"
}
```

Layout rules enforced by the exporter (matching Claude's plugin build guide at <https://claude.com/docs/plugins/build>):

- only `plugin.json` lives inside `.claude-plugin/`; `README.md` and `LICENSE` sit at the plugin root and `README.md` is generated with well over 40 words;
- no top-level `bin/` directory is emitted;
- `license` is `"MIT"` only when a `LICENSE` file is bundled (taken from the first selected skill that has one, otherwise from the workspace or library `LICENSE`);
- when `mcp_servers` is provided, `.mcp.json` has the shape `{"mcpServers": { ... }}`. Local command servers (`command` or `type: "stdio"`) add the `local_mcp_not_in_chat` degradation and require confirmation: they run only in Claude Code and Cowork desktop, not in claude.ai chat.

Upload through <https://claude.ai/plugins> with Plugins -> Add -> Upload plugin. See <https://support.claude.com/en/articles/13837440-use-plugins-in-claude>.

## `marketplace`

The export writes `<out_dir>/organon-marketplace/`. If that directory already exists and is non-empty, it is replaced only when it contains the `ORGANON_MARKETPLACE.json` marker written by Organon; otherwise the call fails with `invalid_input` and the message `refusing to overwrite unmanaged non-empty directory`, leaving user files untouched. The tree is built in a sibling temporary directory and swapped into place with renames, so a failed export never leaves a half-written marketplace.

### Claude / cross-vendor layout (`marketplace_format: "claude"`, default)

```text
organon-marketplace/
├── ORGANON_MARKETPLACE.json
├── README.md
├── LICENSE
├── .claude-plugin/
│   └── marketplace.json
└── plugins/
    └── my-bundle/
        ├── .claude-plugin/plugin.json
        ├── README.md
        ├── LICENSE
        └── skills/...
```

`.claude-plugin/marketplace.json`:

```json
{
  "name": "my-bundle",
  "plugins": [
    {"name": "my-bundle", "source": "./plugins/my-bundle"}
  ]
}
```

`plugins/my-bundle/.claude-plugin/plugin.json` uses the same fields as `plugin_zip` (`name`, `displayName`, `version`, `description`, `license`). This single layout is accepted by both Claude plugin marketplaces and OpenAI workspace GitHub marketplace import, which supports `.claude-plugin/marketplace.json` and `.claude-plugin/plugin.json`.

### Native Codex layout (`marketplace_format: "codex"`)

```text
organon-marketplace/
├── ORGANON_MARKETPLACE.json
├── README.md
├── LICENSE
├── .agents/plugins/marketplace.json
└── plugins/
    └── my-bundle/
        ├── .codex-plugin/plugin.json
        ├── README.md
        ├── LICENSE
        └── skills/...
```

`.agents/plugins/marketplace.json` (shape from <https://learn.chatgpt.com/docs/enterprise/plugin-management>):

```json
{
  "name": "my-bundle",
  "interface": {"displayName": "My Bundle"},
  "plugins": [
    {"name": "my-bundle", "source": {"source": "local", "path": "./plugins/my-bundle"}}
  ]
}
```

`source.path` is relative to the marketplace root, not to `.agents/plugins/`. `plugins/my-bundle/.codex-plugin/plugin.json`:

```json
{
  "name": "my-bundle",
  "version": "0.1.0",
  "description": "Bundle of 1 skill exported by Organon",
  "interface": {
    "displayName": "My Bundle",
    "shortDescription": "Bundle of 1 skill exported by Organon"
  }
}
```

This is a skills-only bundle: it deliberately omits the optional `apps` field, which would point at an `.app.json` application declaration that Organon does not generate. The `claude` format remains the cross-vendor option.

### Importing a marketplace from Git

- Claude: push the `organon-marketplace` directory (or its parent) to a Git repository, then open <https://claude.ai/plugins>, choose Add marketplace -> Add from Git repository and enter the repository URL and subdirectory if any. See <https://support.claude.com/en/articles/13837440-use-plugins-in-claude>. Plugins are available on all plans; when signed in with a Claude account, plugins are synced one way from the Claude account to Claude Code (v2.1.273+), so avoid managing the same skill both in the cloud plugin directory and as a local library switch.
- OpenAI ChatGPT workspaces: a Business or Enterprise workspace admin opens Admin Console -> Plugins -> Add -> Import marketplace and enters the repository URL, optional `Path` subdirectory (the folder containing the manifest), and branch, tag or commit. Per <https://help.openai.com/en/articles/20001504-importing-and-syncing-plugin-marketplaces-from-github>, marketplaces sync on a daily schedule and can be refreshed with Sync now; the first import can take up to an hour and later syncs minutes, and syncing a marketplace does not grant app authorization.

## `markdown`

The Markdown bundle is for chat-only hosts: each selected skill contributes `## Skill: <name>` followed by its `SKILL.md` body with frontmatter stripped, then inline `references/*.md` and `references/*.txt` files while the byte budget allows. `bundle_name` (or `plugin_name`) defaults to `organon-skill-bundle`; `budget_bytes` defaults to 65536 and is capped at 1 MiB.

Two files are written: `<bundle_name>.md` and `<bundle_name>.degradations.json`:

```json
{
  "degradations": [ ... ],
  "omitted": [ ... ],
  "sections": [
    {"skill": "plain-skill", "item": "SKILL.md", "status": "included", "full_bytes": 120, "included_bytes": 120},
    {"skill": "script-skill", "item": "scripts/helper.py", "status": "omitted", "reason": "not_inlineable_in_markdown", "full_bytes": 45, "included_bytes": 0}
  ],
  "budget_bytes": 65536,
  "used_bytes": 120
}
```

Every section is `included`, `truncated` or `omitted`; truncation never splits a UTF-8 code point and `used_bytes` never exceeds `budget_bytes`. Scripts and non-markdown assets are listed as omitted and are never presented as executable. Paste the Markdown into project or custom instructions of the target app.

## `publish_git` / `organon publish-github`

`POST /api/export/github` (CLI `publish-github`) generates the marketplace tree directly inside a local Git repository:

1. `repo_dir` is resolved (relative paths are taken relative to the workspace) and must canonicalize inside the hub's `allowed_roots`; otherwise the call fails with `sandbox_violation`.
2. The directory must be a Git work tree (`git rev-parse --is-inside-work-tree`) and its own top-level (`git rev-parse --show-toplevel` must equal `repo_dir`). This prevents Git's parent-directory discovery from ever staging or committing into an unrelated ancestor repository.
3. `git status --porcelain` must be empty unless `allow_dirty` is `true`; otherwise the call fails with `invalid_input` and the message `Repository has uncommitted changes; commit/stash them or pass allow_dirty=true`. Nothing is written. Unrelated tracked or untracked work is never staged, committed or deleted.
4. The marketplace tree is written to the repository root, or beneath an optional relative `subdir` (traversal, absolute paths, drive prefixes and backslashes are rejected). Written paths are returned in `written` as repo-relative POSIX paths. Files from earlier publishes with different plugin names are left in place; delete stale plugin folders yourself.
5. With `commit` defaulting to `true`, only the exact paths written by this call are staged with `git add -- <paths...>`. If nothing is staged the result is `status: "nothing_to_commit"`, `committed: false`, with the current `HEAD` SHA. Otherwise `git commit -m <commit_message>` (default `Update skill marketplace via Organon`) runs and `commit_sha` is read from `git rev-parse HEAD`. With `commit: false` files are written only (`status: "exported_only"`, `commit_sha: ""`).
6. `push` defaults to `false` and `git push` runs only when `push: true` and a commit was created. Every Git subprocess runs with `GIT_TERMINAL_PROMPT=0` and a null stdin, so it fails fast instead of hanging on a credential prompt. A failed push returns `git_push_failed`; the local commit remains and the message names its SHA.
7. Commit failures return `git_commit_failed` with a short sanitized message (unconfigured identity is reported as `author identity is not configured`), never a raw dump of local paths.
8. `repo_dir_label` is the repository folder name only, not its absolute path. `import_instructions` includes the exact `Path` value for the OpenAI import form (`team-tools` for a subdirectory, or leave empty for the repository root) and states whether the commit was pushed.

The response contains `repo_dir_label`, `written`, `committed`, `commit_sha`, `pushed`, `status` (`committed`, `pushed`, `nothing_to_commit` or `exported_only`) and `import_instructions`. As with directory export, a `local_path_dependency` finding returns a `needs_confirmation` preview before any write unless `allow_partial` is `true`.

## Limitations

- Compatibility levels are static heuristics over file names and script text; they do not prove a script runs in any sandbox and say nothing about model performance.
- Organon never uploads to Anthropic or OpenAI; it only writes local files and, when explicitly requested, runs `git push`. Platform availability, menus and account requirements can change; the official pages above are authoritative.
- Claude cloud plugins and local harness switching are separate mechanisms; syncing plugins into Claude Code does not update Organon's link/matrix records.
- Skill folders are packaged as-is apart from the ignored cache/hidden files above; symlinked skill directories and files are skipped rather than followed.
- Marketplaces bundle a single plugin per export; multiple plugins require separate exports or manual manifest edits.

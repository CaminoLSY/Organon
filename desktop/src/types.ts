export interface Collection {
  name: string;
  description?: string;
  skills: string[];
}

export interface StateTarget {
  id: string;
  label: string;
  kind: string;
  skills_dir?: string;
  cloud: boolean;
}

export interface StateResponse {
  workspace_label: string;
  library_label: string;
  targets: StateTarget[];
  collections: Collection[];
}

export interface AuditFinding {
  code: string;
  level?: string;
  message: string;
  line?: number;
}

export interface AuditInfo {
  status: string;
  errors: number;
  warnings: number;
  findings?: AuditFinding[];
}

export interface LibrarySkill {
  name: string;
  dir_name?: string;
  description: string;
  tree_sha256: string;
  files_count: number;
  size_bytes?: number;
  est_tokens: number;
  est_desc_tokens?: number;
  audit: AuditInfo;
}

export interface MatrixCell {
  status: string;
  glyph?: string;
  entry_kind?: string;
  detail?: string;
  in_selection?: boolean;
}

export interface MatrixTarget {
  id: string;
  label: string;
  kind: string;
  cloud: boolean;
  mounted_count: number;
  est_tokens_total: number;
  token_budget_est?: number;
  shared_directories_with?: string[];
}

export interface MatrixRow {
  name: string;
  in_library: boolean;
  per_target: Record<string, MatrixCell>;
}

export interface SharedDirectoryGroup {
  canonical: string;
  targets: string[];
  note?: string;
}

export interface ConflictItem {
  type: string;
  skills: string[];
  detail?: string;
}

export interface MatrixResponse {
  library: LibrarySkill[];
  targets: MatrixTarget[];
  matrix_rows: MatrixRow[];
  shared_directories: SharedDirectoryGroup[];
  conflicts: ConflictItem[];
  summary: {
    library_count: number;
    target_count: number;
    updates_pending: number;
    drifted: number;
    broken_links: number;
    conflicts_count?: number;
    static_audit_warnings?: number;
  };
}

export interface CompatibilityItem {
  skill?: string;
  target_class?: string;
  item: string;
  reason_code: string;
  detail: string;
}

export interface CompatibilityInfo {
  local_harness?: string;
  cloud_code_execution?: string;
  chat_only?: string;
  degradations?: CompatibilityItem[];
  note?: string;
}

export interface SkillDetailTarget {
  id: string;
  label: string;
  status: string;
  state_label: string;
  entry_kind?: string;
  source_path?: string;
  source_label?: string;
}

export interface SkillDetail {
  name: string;
  description: string;
  tree_sha256: string;
  est_tokens: number;
  files_count: number;
  capabilities?: {
    has_scripts: boolean;
    scripts?: string[];
    has_references?: boolean;
    reference_files?: string[];
    has_local_paths?: boolean;
  };
  compatibility?: CompatibilityInfo;
  targets: SkillDetailTarget[];
  audit: AuditInfo;
  compatibility_note?: string;
}

export interface DiffLine {
  kind: string;
  text: string;
}

export interface PlanAction {
  target_id: string;
  op: 'add' | 'update' | 'unchanged' | 'remove' | string;
  skill: string;
  path?: string;
  entry_kind_before?: string;
  entry_kind_after?: string;
  reason?: string;
  diff?: DiffLine[];
}

export interface PlanSummary {
  add: number;
  update: number;
  unchanged: number;
  remove: number;
}

export interface PlanResponse {
  plan_id: string;
  target_id: string;
  summary: PlanSummary;
  actions: PlanAction[];
  warnings?: string[];
  selection?: unknown;
}

export interface ApplyResponse {
  txn_id: string;
  applied: PlanSummary & { warnings?: string[] };
  receipt_sha256?: string;
  matrix?: MatrixResponse;
}

export interface UndoResponse {
  undone: boolean;
  txn_id: string;
  restored: number;
  skipped_external_changes?: string[];
  matrix?: MatrixResponse;
}

export interface ExportResult {
  needs_confirmation: boolean;
  format?: string;
  files?: { name: string; path: string; sha256: string; size_bytes: number }[];
  directory?: string | null;
  degradations?: CompatibilityItem[];
  import_instructions?: string;
  import_url?: string;
  warnings?: string[];
  summary?: { skill_count?: number; degradation_count?: number };
}

export interface GitPublishResult {
  repo_dir_label: string;
  written: string[];
  committed: boolean;
  commit_sha: string;
  pushed: boolean;
  status?: string;
  import_instructions?: string;
}

export const APP_VERSION = '0.3.0';

export interface SkillFileEntry {
  path: string;
  size_bytes: number;
  sha256: string;
  kind: string;
  editable: boolean;
  text: string | null;
  binary: boolean;
}

export interface SkillBackupItem {
  backup_id: string;
  time_utc: string;
  note: string;
  snapshot_after?: string;
}

export interface SkillPackage {
  name: string;
  dir_name: string;
  description: string;
  body: string;
  extra_frontmatter: string[];
  frontmatter_raw?: string;
  snapshot: string;
  est_tokens: number;
  est_desc_tokens?: number;
  audit: AuditInfo;
  files: SkillFileEntry[];
  backups: SkillBackupItem[];
  description_note?: string;
}

export interface SavePackageResponse {
  saved: boolean;
  name: string;
  snapshot: string;
  backup_id: string;
  audit: AuditInfo;
  matrix: MatrixResponse;
  package: SkillPackage;
}

export interface RestorePackageResponse {
  restored: boolean;
  backup_id?: string;
  pre_restore_backup_id?: string;
  snapshot: string;
  matrix: MatrixResponse;
  package: SkillPackage;
}

export interface ToggleResponse {
  noop?: boolean;
  txn_id?: string | null;
  applied?: { add?: number; update?: number; remove?: number; unchanged?: number };
  matrix: MatrixResponse;
  plan_id?: string;
}

export interface ImportSkillResponse {
  imported: boolean;
  name: string;
  matrix: MatrixResponse;
  package: SkillPackage;
}

export interface HistoryItem {
  txn_id: string;
  time_utc: string;
  target_id: string;
  add: number;
  update: number;
  remove: number;
  status: string;
  can_undo: boolean;
}


/** Shared JSON shapes mirroring `docs/API_CONTRACT.md`. */

export type LinkMode = 'copy' | 'link' | 'auto';

export interface TargetSpec {
  id: string;
  label: string;
  kind: string;
  cloud: boolean;
  skills_dir?: string;
}

export interface Collection {
  name: string;
  description?: string;
  skills: string[];
}

export interface AppState {
  workspace_label: string;
  library_label: string;
  targets: TargetSpec[];
  collections: Collection[];
}

export interface AuditFinding {
  code: string;
  level: string;
  message: string;
}

export interface AuditInfo {
  status: 'ok' | 'warn' | 'error' | string;
  errors: number;
  warnings: number;
  findings: AuditFinding[];
}

export interface LibrarySkill {
  name: string;
  dir_name: string;
  description: string;
  tree_sha256: string;
  files_count: number;
  size_bytes: number;
  est_tokens: number;
  audit: AuditInfo;
  est_tokens_basis?: string;
}

export interface TargetSkillEntry {
  name: string;
  tree_sha256?: string;
  entry_kind?: string;
  is_link?: boolean;
  source_path?: string;
  broken_link?: boolean;
  managed_by_organon?: boolean;
}

export interface MatrixTarget {
  id: string;
  label: string;
  kind: string;
  cloud: boolean;
  mounted_count: number;
  est_tokens_total: number;
  token_budget_est: number;
  install_dir_label?: string;
  skills_dir?: string;
  skills: TargetSkillEntry[];
  shared_directories_with?: string[];
}

export type CellStatus =
  | 'synced'
  | 'drifted'
  | 'missing'
  | 'linked_shared'
  | 'not_in_library'
  | 'broken_link'
  | 'exported_unverified';

export interface MatrixCell {
  status: CellStatus | string;
  glyph: string;
  entry_kind?: string;
  detail?: string;
  in_selection?: boolean;
}

export interface MatrixRow {
  name: string;
  in_library: boolean;
  per_target: Record<string, MatrixCell>;
}

export interface SharedDirectory {
  canonical: string;
  targets: string[];
  note?: string;
}

export interface Conflict {
  type: string;
  skills: string[];
  detail: string;
}

export interface MatrixSummary {
  library_count: number;
  target_count: number;
  updates_pending: number;
  drifted: number;
  broken_links: number;
  static_audit_warnings: number;
  est_tokens_note: string;
}

export interface MatrixData {
  library: LibrarySkill[];
  targets: MatrixTarget[];
  matrix_rows: MatrixRow[];
  shared_directories: SharedDirectory[];
  conflicts: Conflict[];
  summary: MatrixSummary;
}

export interface Capabilities {
  has_scripts: boolean;
  scripts: string[];
  has_references: boolean;
  reference_files: string[];
  has_local_paths: boolean;
}

export interface Degradation {
  target_class: string;
  item: string;
  reason_code: string;
  detail: string;
}

export interface Compatibility {
  local_harness: string;
  cloud_code_execution: string;
  chat_only: string;
  degradations: Degradation[];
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
  params_tokens?: number;
  est_tokens: number;
  files_count: number;
  capabilities?: Capabilities;
  compatibility: Compatibility;
  targets: SkillDetailTarget[];
  audit: AuditInfo;
  compatibility_note?: string;
}

export interface DiffLine {
  kind: '+' | '-' | ' ' | string;
  text: string;
}

export type PlanOp = 'add' | 'update' | 'unchanged' | 'remove';

export interface PlanAction {
  target_id?: string;
  op: PlanOp | string;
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

export interface PlanResult {
  plan_id: string;
  target_id?: string;
  summary: PlanSummary;
  changes_summary?: { target_id: string; summary: PlanSummary }[];
  actions: PlanAction[];
  warnings?: string[];
  safety?: Record<string, boolean>;
  selection?: unknown;
}

export interface TargetChange {
  target_id: string;
  skills: string[];
  remove_skills: string[];
  prune_managed: boolean;
  link_mode: LinkMode;
}

export interface PlanPayload {
  changes: TargetChange[];
  link_mode: LinkMode;
}

export interface ApplyResult {
  txn_id: string;
  applied: Partial<PlanSummary> & Record<string, number>;
  receipt_sha256?: string;
  matrix?: MatrixData;
}

export interface UndoResult {
  undone: boolean;
  txn_id: string;
  restored?: number;
  skipped_external_changes?: string[];
  partial?: boolean;
  matrix?: MatrixData;
}

export interface HistoryTxn {
  txn_id: string;
  time_utc: string;
  target_id?: string;
  add: number;
  update: number;
  remove: number;
  status: string;
  can_undo: boolean;
}

export interface ExportFile {
  name: string;
  path?: string;
  sha256?: string;
  size_bytes?: number;
}

export interface ExportDegradation {
  skill?: string;
  target_class?: string;
  item: string;
  reason_code: string;
  detail: string;
}

export type ExportFormat = 'skill_zip' | 'plugin_zip' | 'marketplace' | 'markdown';

export interface ExportRequest {
  format: ExportFormat;
  skills: string[];
  allow_partial?: boolean;
  out_dir?: string;
  plugin_name?: string;
  display_name?: string;
  version?: string;
  marketplace_format?: 'claude' | 'codex';
  budget_bytes?: number;
}

export interface ExportResult {
  needs_confirmation?: boolean;
  format?: string;
  files?: ExportFile[];
  directory?: string | null;
  degradations?: ExportDegradation[];
  import_instructions?: string;
  preview?: unknown;
}

export interface GitPublishRequest {
  repo_dir: string;
  format: 'claude' | 'codex';
  plugin_name: string;
  display_name?: string;
  version?: string;
  skills: string[];
  commit: boolean;
  push: boolean;
  commit_message?: string;
  subdir?: string;
  allow_dirty?: boolean;
}

export interface GitPublishResult {
  repo_dir_label?: string;
  written?: string[];
  committed?: boolean;
  commit_sha?: string;
  pushed?: boolean;
  import_instructions?: string;
  status?: string;
  message?: string;
}

export type ToastKind = 'success' | 'error' | 'warning' | 'info';

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastItem {
  id: string;
  kind: ToastKind;
  title: string;
  message?: string;
  action?: ToastAction;
}

export type PushToast = (toast: Omit<ToastItem, 'id'>) => void;

export type PageKey = 'skills' | 'export' | 'targets';

export type Page = PageKey;

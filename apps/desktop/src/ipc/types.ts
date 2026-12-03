// IPC types — mirror of apps/desktop/src-tauri/src/commands.rs (camelCase).
// Keep both sides in sync when changing a command.

export interface Status {
  configPath: string;
  configExists: boolean;
  rulesPath: string;
  rulesExists: boolean;
  dbPath: string;
  /** Folders currently being watched (empty while paused / not configured). */
  watching: string[];
  paused: boolean;
  indexing: boolean;
  pendingCount: number;
  filesIndexed: number;
  lastError: string | null;
  hotkey: string;
  /** AI step: off (not enabled) | ready | unavailable (key/network…) | starting. */
  aiState: "off" | "ready" | "unavailable" | "starting";
  /** "provider / model" when ready, the reason otherwise. */
  aiDetail: string | null;
  /** Network watch folders unreachable right now (paused, retried every 60 s). */
  offline: string[];
  /** First-run wizard finished; nothing is watched or moved before that (M8). */
  onboarded: boolean;
  /** Semantic search: off | ready | unavailable (repeated failures, words only). */
  semanticState: "off" | "ready" | "unavailable";
  /** Embedding model when on, the reason otherwise. */
  semanticDetail: string | null;
  /** (M11) Configured watch folders (also while paused). */
  watchTotal: number;
  watchPaths: string[];
  /** (M13) `[[watch]] alias` per watchPaths entry (null = default name). */
  watchAliases: (string | null)[];
  /** (M11) Watch folders organized in place, and distinct "모으기" roots. */
  organizeInPlace: number;
  organizeRoots: string[];
  /** (M11) Newer release found by the last update check. */
  update: UpdateInfo | null;
  /** (0.18.1) A long job running now (apply / undo…). */
  job: JobInfo | null;
}

/** (M11) Latest release vs. this version (core `update::UpdateInfo`). */
export interface UpdateInfo {
  current: string;
  latest: string;
  newer: boolean;
  /** Installer for this OS, or the release page. */
  url: string;
  page: string;
  /** SHA-256 of the installer, from the release. */
  sha256?: string | null;
  /** "지금 업데이트" downloads, verifies and runs the installer (Windows). */
  autoInstall?: boolean;
}

export interface UpdateResult {
  current: string;
  info: UpdateInfo | null;
  error: string | null;
  checkedAt: number;
}

export interface AboutInfo {
  version: string;
  gitSha: string;
  repo: string;
  license: string;
  os: string;
  configPath: string;
  configDir: string;
  dbPath: string;
  dbDir: string;
  logDir: string;
  checkUpdates: boolean;
}

/** (M11) 홈 탭: 감시 현황 + 기존 파일 미정리 수. */
export interface Backlog {
  toMove: number;
  noRule: number;
  total: number;
  capped: boolean;
  /** (M12) Sub-folders to organize as whole items ("새 폴더 N개"). */
  newFolders: number;
  /** (M12) Sub-folders still being copied (not offered yet). */
  settling: number;
  /** (0.13.1) Sub-folders left where they are, with why. */
  kept: { name: string; path: string; reason: string }[];
}
export interface FolderOverview {
  path: string;
  /** (M13) `[[watch]] alias` (null = default name). */
  alias: string | null;
  mode: "in_place" | "collect";
  organizeRoot: string | null;
  network: boolean;
  recursive: boolean;
  state: "ok" | "offline" | "paused" | "idle";
  exclude: number;
  /** null while counting, or for network folders. */
  backlog: Backlog | null;
}
export interface Overview {
  folders: FolderOverview[];
  computing: boolean;
  total: number;
  capped: boolean;
  /** AI on + customers in the context dictionary. */
  canCurate: boolean;
  cap: number;
  /** (M12) New sub-folders over all watch folders. */
  newFolders: number;
  /** (0.14.0) Empty folders (only empty folders / Thumbs.db / desktop.ini inside). */
  empty?: EmptyFolder[];
}

/** (0.14.0) A folder "빈 폴더 정리" can remove. */
export interface EmptyFolder {
  name: string;
  path: string;
  root: string;
  /** Empty sub-folders that go with it. */
  subFolders: number;
}

export interface EmptyRemoveResult {
  batchId: string;
  removed: number;
  failed: string[];
}

/** (M12) "고객사별 보기". */
export interface CustomerStat {
  name: string;
  /** Existing customer folders (one per watch folder anchor). */
  dirs: string[];
  /** Issue / date folders directly in them. */
  issues: number;
  files: number;
  /** Newest file's mtime (Unix seconds). */
  last: number | null;
  capped: boolean;
}

/** "semantic" = found by meaning only (no word matched). */
export type MatchedIn = "name" | "content" | "both" | "filter" | "semantic";

/** (0.21.0) A folder whose name has the search words (SPEC §14.32). */
export interface FolderHit {
  path: string;
  name: string;
  /** Name with matches wrapped in MARK_START / MARK_END. */
  nameHighlight: string;
  /** Indexed files anywhere under it. */
  files: number;
  /** Newest file under it (Unix seconds). */
  mtime: number;
  /** Levels below its watch folder / organized root. */
  depth: number;
}

export interface SearchHit {
  path: string;
  name: string;
  dir: string;
  ext: string | null;
  size: number;
  /** Unix seconds. */
  mtime: number;
  matchedIn: MatchedIn;
  /** File name with matches wrapped in MARK_START / MARK_END. */
  nameHighlight: string;
  /** Body excerpt with matches wrapped in MARK_START / MARK_END. */
  snippet: string;
  textStatus: "none" | "ok" | "unsupported" | "failed" | "skipped";
  exists: boolean;
  /** Cosine similarity to the query (0..1) when semantic search ranked it. */
  similarity: number | null;
  /** (M9) Encrypted vault zip (🔒); opening decrypts a temporary copy. */
  vault: boolean;
  /** (M9) "주민번호 2 · 이름+휴대전화 15" when judged personal. */
  pii: string | null;
  /** (M15) The body text was read from the picture / scan (OCR). */
  ocr: boolean;
  /** (M16) The body has the AI's description of the picture. */
  vision: boolean;
}

/** Words + meaning search (search_semantic). */
export interface SearchResult {
  hits: SearchHit[];
  /** fts = words only; hybrid = words + meaning. */
  mode: "fts" | "hybrid";
  /** The query read like a question/sentence (meaning weighted up). */
  natural: boolean;
  /** Why meaning did not take part. */
  note: string | null;
}

/** (M15) Text recognition of images and scanned PDFs (ocr_status). */
export interface OcrStatus {
  enabled: boolean;
  /** "Windows 내장 OCR · 한국어"; null = no engine on this PC. */
  engine: string | null;
  /** Why there is no engine, or a hint (missing language pack). */
  note: string | null;
  pending: number;
  ok: number;
  empty: number;
  failed: number;
}

/** (M16) Picture descriptions by the AI's vision model (vision_status). */
export interface VisionStatus {
  enabled: boolean;
  /** "anthropic · claude-haiku-4-5"; null = no AI model set up. */
  model: string | null;
  /** `[vision] model` as written ("" = the classify model). */
  modelOverride: string;
  /** Pictures stay on this PC (Ollama). */
  local: boolean;
  /** Why nothing is sent now. */
  note: string | null;
  pending: number;
  ok: number;
  empty: number;
  failed: number;
  /** Judged personal information: never sent. */
  skipped: number;
  today: number;
  dailyLimit: number;
  total: number;
  costUsd: number;
}

export interface SemanticStatus {
  state: "off" | "ready" | "unavailable";
  detail: string | null;
  /** Files with a current vector / indexed files. */
  embedded: number;
  files: number;
}

/** Start at login (tray only). */
export interface Autostart {
  /** general.start_on_login */
  wanted: boolean;
  /** Registered with the OS now; null in dev builds (not applied). */
  registered: boolean | null;
  error: string | null;
}

/** Highlight markers used by the backend (Unicode private use area). */
export const MARK_START = "";
export const MARK_END = "";

export interface PendingItem {
  id: number;
  path: string;
  name: string;
  dir: string;
  suggestedDest: string | null;
  /** Rule that asked for confirmation (source "rule"). */
  rule: string | null;
  source: "rule" | "ai";
  /** AI confidence 0..1 (source "ai"). */
  confidence: number | null;
  /** AI's one-line reason (source "ai"). */
  reason: string | null;
  /** AI-suggested new file name. */
  suggestedName: string | null;
  /** Unix seconds. */
  createdAt: number;
  exists: boolean;
  size: number | null;
  /** (M9) Approving locks the file into an encrypted zip. */
  encrypt: boolean;
  /** (M9) "주민번호 2 · 이름+휴대전화 15". */
  pii: string | null;
  /** (M14) An identical file already has this name in the suggested folder. */
  duplicateOf: string | null;
  /** (0.18.0) "어느 고객사 로그인가요?" — pick a customer folder. */
  askCustomer: AskCustomer | null;
  /** (0.19.0) A folder the user made, moved whole: files inside. */
  folderFiles: number | null;
}

/** (0.18.0, SPEC §14.24) */
export interface AskCustomer {
  /** "2026-06-28 로그" */
  what: string;
  /** "m2x_rcs": remembered as the customer's alias when asked to. */
  prefix: string | null;
  choices: CustomerChoice[];
}

export interface CustomerChoice {
  name: string;
  dir: string;
  exists: boolean;
  /** In the dictionary / cache (not only a folder). */
  known: boolean;
}

/** (M14) `[mover] duplicate_policy`. */
export type DuplicatePolicy = "skip" | "rename" | "replace";

/** Confirm popup actions (SPEC §5.3). */
export type Decision =
  // destDir null = suggested folder; newName = "이름 바꿔 이동"; onDuplicate = answer to "똑같은 파일이 이미 있습니다"
  | { kind: "move"; destDir: string | null; newName?: string | null; onDuplicate?: DuplicatePolicy | null }
  | { kind: "skip" }
  | { kind: "ignore" };

export interface Resolution {
  kind: "moved" | "duplicate" | "already_in_place" | "skipped" | "ignored" | "gone";
  path: string;
  dst: string | null;
  batchId: string | null;
  /** (M14) "똑같은 파일이 이미 …에 있어 그대로 둠". */
  message?: string | null;
}

/** serde `Result<T, String>`: `{ Ok: T }` or `{ Err: string }`. */
export type BatchResult<T> = { Ok: T } | { Err: string };

export interface UndoResult {
  /** [from, to] pairs. */
  restored: [string, string][];
  conflicts: string[];
  /** (M14) Files in the trash that undo cannot bring back ("휴지통 열기"). */
  inTrash: string[];
}

export interface WatchFolder {
  path: string;
  /** (M13) Display name; null = default (바탕화면 / 다운로드 / 문서 / 사진 / last folder name). */
  alias: string | null;
  kind: "local" | "network";
  recursive: boolean;
  indexContent: boolean;
  /** Seconds; null = default (network 120 s, local: no polling). */
  pollIntervalS: number | null;
  /** Network only: polling only, no OS change events. */
  pollOnly: boolean;
  /** Network only: "HH:MM-HH:MM" window for background body-text indexing. */
  contentIndexWindow: string | null;
  /** M8: in_place = sub-folders inside this folder; collect = under organizeRoot. */
  mode: OrganizeMode;
  /** collect: folder the category folders go under. */
  organizeRoot: string | null;
  /** Sub-folders Tidy leaves alone (absolute paths inside this folder). */
  exclude: string[];
}

export type OrganizeMode = "in_place" | "collect";

export interface Settings {
  configPath: string;
  watches: WatchFolder[];
  rulesPath: string;
  rulesText: string;
  rulesExists: boolean;
  /** Effective database path. */
  dbPath: string;
  /** `[store] path` from config.toml, null = default location. */
  dbPathCustom: string | null;
  dbPathDefault: string;
  quietMode: boolean;
  hotkey: string;
  autostart: Autostart;
  /** (M11) `[general] check_updates`. */
  checkUpdates: boolean;
  /** Shortcut files (.lnk/.url/…) stay where they are. */
  keepShortcuts: boolean;
  /** (M14) `[mover] duplicate_policy`. */
  duplicatePolicy: DuplicatePolicy;
}

export interface SaveSettingsArgs {
  watches: WatchFolder[];
  dbPathCustom: string | null;
  quietMode: boolean;
  hotkey: string;
  rulesText: string;
  startOnLogin: boolean;
  checkUpdates: boolean;
  keepShortcuts: boolean;
  /** (M14) Absent = unchanged. */
  duplicatePolicy?: DuplicatePolicy;
}

export interface RulesCheck {
  ok: boolean;
  rules: string[];
  error: string | null;
}

export type ActivityKind =
  | "moved"
  | "pending"
  | "duplicate"
  | "no_rule"
  | "skipped"
  | "error"
  | "warning"
  | "info";

export interface Activity {
  kind: ActivityKind;
  path: string;
  detail: string;
  /** Unix seconds. */
  at: number;
  /** (M14) duplicate: the identical file already there. */
  existing?: string;
}

export type MainTab = "activity" | "pending" | "report" | "history" | "settings";

/** (M13) Settings pages (`#/main/settings/<key>`). */
export type SettingsKey = "watch" | "rules" | "context" | "ai" | "security" | "nas" | "advanced";

/** (M13) 홈 "오늘 한 일" (core `report::today`, snake_case). */
export interface DoneItem {
  at: number;
  name: string;
  src: string;
  dest_dir: string;
  is_dir: boolean;
  files: number;
  batch_id: string;
}
export interface TodaySummary {
  moved: number;
  undone: number;
  items: DoneItem[];
}

// ── M8: rule cards, wizard, folder tree ─────────────────────────────────

/** One [[rule]] of rules.toml as the card editor shows it ("" / null = not set). */
export interface RuleCard {
  /** Index of the [[rule]] table it came from; null = new. */
  origin: number | null;
  name: string;
  enabled: boolean;
  confirm: boolean;
  ext: string[];
  nameContains: string;
  nameRegex: string;
  /** Bytes ("1048576") or "10MB". */
  minSize: string;
  maxSize: string;
  olderThanDays: number | null;
  newerThanDays: number | null;
  fromDir: string;
  dest: string;
  /** (M9) "" (never) | "pii" | "always". */
  encrypt: string;
  /** Keys the card does not edit (kept as they are, e.g. ai_auto). */
  otherKeys: string[];
}

/** Core JSON (snake_case). */
export interface RulePreview {
  index: number;
  name: string;
  count: number;
  examples: string[];
  sample_dest: string | null;
}

export interface PreviewReport {
  rules: RulePreview[];
  scanned: number;
  unmatched: number;
  truncated: boolean;
  skipped: string[];
  missing: string[];
}

export interface EditorState {
  text: string;
  ok: boolean;
  error: string | null;
  cards: RuleCard[] | null;
  preview: PreviewReport | null;
}

export interface Starter {
  id: string;
  title: string;
  summary: string;
  card: RuleCard;
}

export interface SuggestedFolder {
  label: string;
  path: string;
  exists: boolean;
  checked: boolean;
}

export interface WizardInfo {
  onboarded: boolean;
  watches: WatchFolder[];
  suggested: SuggestedFolder[];
  starters: Starter[];
  existingRules: string[];
}

export interface FinishResult {
  status: Status;
  existingFiles: number;
  matchingFiles: number;
  folders: string[];
}

export interface FsRoot {
  label: string;
  path: string;
  kind: "drive" | "home" | "favorite" | "watch" | "anchor";
}

export interface DirEntry {
  name: string;
  path: string;
}

/** Core JSON (snake_case). */
export interface RuleDrafts {
  summary: string;
  drafts: { card: RuleCard; reason: string }[];
  rejected: { name: string; dest: string; reason: string }[];
}

export const emptyCard = (): RuleCard => ({
  origin: null,
  name: "",
  enabled: true,
  confirm: false,
  ext: [],
  nameContains: "",
  nameRegex: "",
  minSize: "",
  maxSize: "",
  olderThanDays: null,
  newerThanDays: null,
  fromDir: "",
  dest: "",
  encrypt: "",
  otherKeys: [],
});

export type AiProvider = "anthropic" | "openai" | "ollama" | "";

/** `[ai]` + the active profile's classify model. The API key is never sent back. */
export interface AiSettings {
  enabled: boolean;
  activeProfile: string;
  profiles: string[];
  provider: AiProvider;
  model: string;
  baseUrl: string;
  /** Keychain entry name, e.g. "tidy/anthropic". */
  keyRef: string;
  /** Anthropic effort ("low" | "medium" | …) or "". */
  effort: string;
  autoThreshold: number;
  sendContent: boolean;
  /** A key is stored in the OS keychain under keyRef. */
  keyStored: boolean;
  /** Embedding model for semantic search ("" = none; Anthropic has no embeddings). */
  embedProvider: "" | "openai" | "ollama";
  embedModel: string;
  embedBaseUrl: string;
  embedKeyRef: string;
  embedKeyStored: boolean;
  /** Where keys are stored on this machine. */
  keyStore: string;
  /** Remembered settings per classify provider, restored when switching back. */
  saved: Partial<Record<Exclude<AiProvider, "">, ProviderSlot>>;
  /** Same for the embedding provider. */
  embedSaved: Partial<Record<"openai" | "ollama", ProviderSlot>>;
}

/** One provider's remembered settings (AI 연결). Field order matches the backend. */
export interface ProviderSlot {
  model: string;
  baseUrl: string;
  keyRef: string;
  effort: string;
  keyStored: boolean;
}

/** Learner rule suggestion (SPEC §5.2). */
export interface LearnSuggestion {
  key: string;
  ruleName: string;
  count: number;
  examples: string[];
  dest: string;
  ruleToml: string;
}

// ── M5: report / restructure / history ──────────────────────────────────
// These mirror the core's own JSON (snake_case), sent as-is by
// src-tauri/src/report_cmds.rs.

export interface TypeStat { ext: string; count: number; bytes: number }
export interface FolderStat { path: string; bytes: number; files: number }
export interface StaleFile { path: string; bytes: number; last_used: number }
export interface Stats {
  total_files: number;
  total_dirs: number;
  total_bytes: number;
  root_level_files: number;
  by_type: TypeStat[];
  largest_files: FolderStat[];
  largest_dirs: FolderStat[];
  empty_dirs: string[];
  stale_files: number;
  stale: StaleFile[];
}
/** (M14) One copy in a duplicate group (core JSON, snake_case). */
export interface DupFile {
  path: string;
  /** Relative to the report root; null = outside it (정리 위치). */
  rel: string | null;
  modified: number | null;
  in_organize_root: boolean;
}
export interface DupGroup {
  hash: string;
  size: number;
  paths: string[];
  wasted: number;
  files: DupFile[];
  /** Index in `files` kept by default. */
  keep: number;
}
/** (M14) `trash_duplicates` input / result. */
export interface DupTrash { hash: string; keep: string; trash: string[] }
export interface TrashResult { batchId: string; trashed: number; bytes: number; failed: string[] }

export interface Report {
  root: string;
  generatedAt: number;
  staleDays: number;
  /** Folder tree text, depth 3. */
  treeText: string;
  stats: Stats;
  /** Paths are relative to root, "/"-separated. */
  duplicates: DupGroup[];
  /** (M9) "개인정보 의심 파일 N개(미암호화 M개)" (search index). */
  pii: string | null;
  piiSuspected: number;
  piiUnencrypted: number;
  errors: string[];
}

export interface PlannedMove {
  id: number;
  from: string;
  to: string;
  is_dir: boolean;
  files: number;
  bytes: number;
  reason: string;
  warnings: string[];
  /** (M10) The AI's work-context judgement (source "context"). */
  context?: ContextNote | null;
  /** (M10) Locked into an encrypted zip (personal file, vault mode). */
  encrypt?: boolean;
}
/** (M10) Core JSON (snake_case). */
export interface ContextNote {
  entity: string | null;
  issue: string;
  /** Folder date after merging, YYYY-MM-DD. */
  date: string;
  own_date: string;
  doc_kind: string;
  topic: string | null;
  confidence: number;
  reason: string;
  ai_entity: string | null;
  ai_issue: string;
  unclassified: boolean;
  edited: boolean;
  /** (0.11.3) Placed with one click: "guess" (AI's unsure answer) / "kind" (기타/미분류/종류). */
  settled?: "guess" | "kind" | "";
  key: string;
  /** (M12) A folder item's inner tree (a few levels). */
  tree?: string | null;
  /** (0.12.0) Organize root of this item (plans over several watch folders). */
  anchor?: string | null;
  /** (0.12.0) Goes into a folder that is already there, or a new one. */
  folder_state?: "existing" | "new" | "";
  /** (0.12.0) First folder made for it, relative to its organize root. */
  new_dir?: string | null;
}
export interface Plan {
  id: number;
  root: string;
  source: "rules" | "ai" | "context" | "command" | "relocate" | "imported" | "compact" | "review" | "rebuild";
  created_at: number;
  summary: string;
  folders: { path: string; reason: string }[];
  moves: PlannedMove[];
  rejected: { from: string; to: string; reason: string }[];
  applied_batch: string | null;
  /** (M10) Organize root layouts use. */
  anchor?: string | null;
  /** (0.12.0) "모든 감시 폴더" plan: the folders it gathered from (root = organize root). */
  sources?: string[];
}
export interface Preview {
  before: string;
  after: string;
  /** [from, to] pairs leaving the folder. */
  outside: [string, string][];
  files_moved: number;
  /** Folders left empty (kept — nothing is deleted). */
  emptied: string[];
  /** (0.12.0) Work-context plans: the folder layout of the selected items. */
  structure?: StructDir[];
}
/** (0.12.0) One folder of a work-context plan's proposed layout. */
export interface StructDir {
  anchor: string;
  /** Relative to anchor, "/"-separated. */
  path: string;
  depth: number;
  exists: boolean;
  items: number;
  files: number;
}
export interface PlanResult { plan: Plan; preview: Preview }
/** (M19) "정리 위치 점검" result: a plan only when something should move. */
export interface ReviewResult {
  plan: Plan | null;
  preview: Preview | null;
  summary: string;
  /** Folders merged into another (split customer / same issue). */
  merged: number;
  /** Small folders folded one level up. */
  folded: number;
  /** Loose top files the rules place. */
  byRules: number;
  /** Files the AI placed. */
  byAi: number;
  /** Files the AI could place but was not asked to ("AI로 이것도 보기"). */
  aiWaiting: number;
  aiError: string | null;
  /** (0.16.0) Customer files that go to the customer's folder by kind. */
  toCustomer: number;
  /** (0.16.0, rebuild) Customers that get a new folder. */
  newCustomers: string[];
  /** (0.16.0, rebuild) More moves than one plan holds: run again after applying. */
  capped: boolean;
}
/** (0.16.1) "정리 위치 목록 내보내기" result. */
export interface Listing { path: string; files: number; bytes: number; capped: boolean }
export interface DupSkip { path: string; existing: string; message: string }
export interface ApplyResult { batchId: string; moved: number; skipped: string[]; duplicates: DupSkip[]; errors: string[] }
export interface StoredPlan {
  id: number;
  root: string;
  source: string;
  created_at: number;
  applied_batch: string | null;
  applied_at: number | null;
  /** (0.11.1) Items it would move. */
  moves: number;
}

export interface BatchSummary {
  batch_id: string;
  first_at: number;
  last_at: number;
  moves: number;
  undone: number;
  decided_by: "rule" | "ai" | "user" | "restructure";
  label: string | null;
  example: string;
  /** (M14) Rows that sent a duplicate to the trash. */
  trashed: number;
}
export interface MoveLogEntry {
  id: number;
  batch_id: string;
  src_path: string;
  dst_path: string;
  decided_by: string;
  rule_name: string | null;
  ai_confidence: number | null;
  moved_at: number;
  undone_at: number | null;
  /** (M6) Logged but the transfer has not finished (long NAS copy, or interrupted). */
  in_progress: boolean;
  /** move | encrypt | trash (M14: src_path went to the trash, dst_path = the copy kept). */
  op?: "move" | "encrypt" | "trash" | "rmdir";
  /** (0.18.0) Where the file is now (later moves followed; undone = back at src). */
  now_path?: string | null;
}

/** (0.18.0, SPEC §14.24) A file Tidy moved, with where it is now. */
export interface FoundMove {
  moveId: number;
  batchId: string;
  name: string;
  nowPath: string;
  srcPath: string;
  dstPath: string;
  movedAt: number;
  decidedBy: string;
  ruleName: string | null;
  undone: boolean;
  movedAgain: boolean;
  encrypted: boolean;
  exists: boolean;
  isDir: boolean;
}

/** Progress of a long copy-verify move to/from a NAS (core snake_case). */
export interface TransferProgress {
  src: string;
  dst: string;
  copied: number;
  total: number;
  phase: "copy" | "verify" | "done";
}

/** (M9) [security.pii] — what counts as personal information. */
export interface PiiSettings {
  enabled: boolean;
  rrn: boolean;
  account: boolean;
  namePhone: boolean;
  nameEmail: boolean;
  minRrn: number;
  minAccount: number;
  minNamePhone: number;
  minNameEmail: number;
  exclude: string[];
  aiCheck: boolean;
}

/** (M9) Settings → 보안(개인정보). Never contains the password. */
export interface SecuritySettings {
  /** rules = 규칙 옵션으로만 (B) · vault = 보안 폴더로 모으기 (A) */
  mode: "rules" | "vault";
  vaultDir: string;
  approval: "confirm" | "auto";
  pii: PiiSettings;
  // read-only
  hasPassword: boolean;
  previousPasswords: number;
  keyStore: string;
  keyError: string | null;
  suspected: number;
  unencrypted: number;
  locked: number;
}

/** (M10) context.toml (core JSON field names). */
export interface ContextDict {
  entity: { name: string; aliases: string[]; notes?: string }[];
  issue_type: { name: string }[];
  doc_kind: { name: string; ext: string[] }[];
}

/** (M10) [curate] fields the settings edit. */
export interface CuratePatch {
  enabled: boolean;
  prefer: boolean;
  template: string;
  other_template: string;
  min_confidence: number;
  /** (0.13.0) New kind / sub-topic folder only with at least this many items. */
  min_folder_items?: number | null;
}

export interface CurateSettings {
  settings: CuratePatch;
  dict: ContextDict;
  contextPath: string;
  contextExists: boolean;
  analysed: number;
  /** (0.12.0) Where files come from: the watch folders. */
  sources?: { path: string; alias: string | null; inPlace: boolean }[];
  /** (0.12.0) Where folders are made, with what is already there (reused). */
  targets?: { path: string; folders: number; names: string[] }[];
}

/** (M10) "파일 N개, 예상 토큰/비용". */
export interface CurateEstimate {
  files: number;
  cached: number;
  to_analyze: number;
  requests: number;
  input_tokens: number;
  output_tokens: number;
  cost_usd: number | null;
  provider: string;
  model: string;
  /** (M12) Items that are whole folders. */
  folders: number;
  /** (M12) Sub-folders still changing (left out this time). */
  unsettled: number;
}

export type ContextSuggestion =
  | { kind: "add_entity"; name: string }
  | { kind: "add_alias"; entity: string; alias: string }
  | { kind: "add_issue_type"; name: string };

export interface ContextEdit {
  plan: Plan;
  preview: Preview;
  suggestions: { suggestion: ContextSuggestion; label: string }[];
}

export interface MoveEdit {
  entity: string | null;
  issue?: string | null;
  docKind?: string | null;
  topic?: string | null;
  /** (M12) The item's own date, YYYY-MM-DD. */
  date?: string | null;
}

/** (M10) "바탕화면에서 뽑기" candidates. */
export interface ContextCandidates {
  entities: { name: string; aliases: string[]; files: number; reason: string; known: boolean }[];
  issue_types: { name: string; known: boolean }[];
  doc_kinds: { name: string; ext: string[]; known: boolean }[];
  files: number;
  /** (0.12.0) Watch folders the files came from. */
  folders?: string[];
}

/** (M17, SPEC §14.14) A natural-language command, interpreted. Nothing moved. */
export interface CommandIntent {
  action: "move" | "find";
  keywords: string[];
  exts: string[];
  after: string | null;
  before: string | null;
  source: string | null;
  destination: string | null;
  min_size: number | null;
  max_size: number | null;
}
export interface FoundFile {
  path: string;
  size: number;
  mtime: number;
  matched_in: "name" | "content" | "both" | "filter" | "semantic";
}
export interface CommandResult {
  text: string;
  intent: CommandIntent;
  parsed_by: "ai" | "rules";
  note: string | null;
  /** "기간 2026-09-01 ~ 2026-09-30", "종류 PDF", "옮길 곳 …" */
  understood: string[];
  files: FoundFile[];
  truncated: boolean;
  destination: { path: string; new_folder: boolean; alternatives: string[] } | null;
  /** Saved move plan (move commands that found files). */
  plan: Plan | null;
  warnings: string[];
}

// ── M18 NAS agent (SPEC §14.15; core `remote::api`, camelCase) ──────────

export interface AgentWatchState {
  path: string;
  alias: string | null;
  online: boolean;
  mode: OrganizeMode;
  organizeRoot: string | null;
  /** Polled instead of change events (too many folders for events). */
  polling: boolean;
}

export interface AgentStatus {
  version: string;
  dataRoot: string;
  watches: AgentWatchState[];
  watching: boolean;
  error: string | null;
  pending: number;
  files: number;
  ocrWaiting: number;
  todayMoved: number;
  startedAt: number;
}

/** NAS path prefix → the same folder as this PC sees it. */
export interface PathMapping {
  remote: string;
  local: string;
}

export interface NasState {
  name: string;
  url: string;
  maps: PathMapping[];
  hasToken: boolean;
  ok: boolean;
  error: string | null;
  status: AgentStatus | null;
}

export interface AgentWatch {
  path: string;
  alias: string | null;
  mode: OrganizeMode;
  organizeRoot: string | null;
  recursive: boolean;
  exclude: string[];
}

export interface AgentSettings {
  dataRoot: string;
  watches: AgentWatch[];
  /** Searched only (nothing moves there). */
  indexOnly: string[];
  /** rules.toml text. */
  rules: string;
}

export interface RemoteDir {
  name: string;
  path: string;
  hasChildren: boolean;
}

export interface ComposeResult {
  text: string;
  /** Saved to Downloads (path), if it could be. */
  saved: string | null;
}

/** A NAS search result: `path` is the NAS's own path. */
export type NasHit = SearchHit & { nas: string; localPath: string | null };

export interface NasSearchResult {
  hits: NasHit[];
  errors: string[];
}

export type NasPendingItem = PendingItem & { nas: string; localPath: string | null };

export interface NasPendingList {
  items: NasPendingItem[];
  errors: string[];
}

export type NasBatch = BatchSummary & { nas: string };

export interface NasBatchList {
  batches: NasBatch[];
  errors: string[];
}

export interface NasResolution {
  kind: Resolution["kind"] | "error";
  path: string;
  dst: string | null;
  batchId: string | null;
  message: string | null;
}

export interface OrganizePreview {
  path: string;
  toMove: number;
  examples: [string, string][];
}

export interface OrganizeResult {
  batchId: string;
  moved: number;
  skipped: number;
  errors: string[];
}

/** (0.18.1) The long job running now (src-tauri/src/job.rs). */
export interface JobInfo {
  /** "미리보기 적용 중" */
  what: string;
  done: number;
  /** 0 = not counted. */
  total: number;
  /** Unix seconds. */
  started: number;
}

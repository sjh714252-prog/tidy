// Typed wrappers for every Tauri command (src-tauri/src/commands.rs).
import { inTauri, invoke } from "./transport";
import type {
  FolderHit,
  JobInfo,
  EmptyRemoveResult,
  AboutInfo,
  Overview,
  UpdateResult,
  AiSettings,
  ApplyResult,
  CommandResult,
  BatchResult,
  BatchSummary,
  MoveLogEntry,
  PlanResult,
  ReviewResult,
  Listing,
  Preview,
  Report,
  StoredPlan,
  Decision,
  DirEntry,
  EditorState,
  FinishResult,
  FsRoot,
  PreviewReport,
  RuleCard,
  RuleDrafts,
  WatchFolder,
  WizardInfo,
  LearnSuggestion,
  PendingItem,
  Resolution,
  RulesCheck,
  SaveSettingsArgs,
  SearchHit,
  FoundMove,
  SearchResult,
  SecuritySettings,
  ContextCandidates,
  ContextEdit,
  ContextSuggestion,
  CurateEstimate,
  CustomerStat,
  CurateSettings,
  MoveEdit,
  SemanticStatus,
  OcrStatus,
  VisionStatus,
  Settings,
  Status,
  DupTrash,
  TrashResult,
  TodaySummary,
  UndoResult,
  AgentSettings,
  ComposeResult,
  NasBatchList,
  NasPendingList,
  NasResolution,
  NasSearchResult,
  NasState,
  OrganizePreview,
  OrganizeResult,
  PathMapping,
  RemoteDir,
} from "./types";

export const getStatus = () => invoke<Status>("get_status");
export const setPaused = (paused: boolean) => invoke<Status>("set_paused", { paused });
export const indexNow = () => invoke<void>("index_now");
/** "search" | "main" | "main:<tab>" | "confirm" */
export const showWindow = (which: string) => invoke<void>("show_window", { which });

/** (M12) `customer`: only that customer's folders. */
export const search = (query: string, limit = 50, customer: string | null = null) =>
  invoke<SearchHit[]>("search", { query, limit, customer });
/** Words + meaning; falls back to words only (with a note) without a model. */
/** (0.21.0) Folders whose name has the words (their own group in the list). */
export const searchFolders = (query: string, limit = 30, customer: string | null = null) =>
  invoke<FolderHit[]>("search_folders", { query, limit, customer });

/** (0.19.1) Stop the search still running in the app (중단 · Esc · 닫기). */
/** (0.21.2) Index being re-scanned / gone files the last search dropped. */
export const searchIndexState = () => invoke<{ indexing: boolean; pruned: number }>("search_index_state");
export const stopSearch = () => invoke<void>("stop_search");

export const searchSemantic = (query: string, limit = 50, customer: string | null = null) =>
  invoke<SearchResult>("search_semantic", { query, limit, customer });
export const semanticStatus = () => invoke<SemanticStatus>("semantic_status");
/** (M15) Text recognition: status, switch (saved right away), retry failed. */
export const ocrStatus = () => invoke<OcrStatus>("ocr_status");
export const setOcrEnabled = (enabled: boolean) => invoke<OcrStatus>("set_ocr_enabled", { enabled });
export const ocrRetry = () => invoke<OcrStatus>("ocr_retry");
/** (M16) Picture descriptions: status, settings (saved right away), retry failed.
 * `model` "" = the classify model; null/undefined = leave as is. */
export const visionStatus = () => invoke<VisionStatus>("vision_status");
export const setVisionSettings = (enabled: boolean, model?: string | null, dailyLimit?: number | null) =>
  invoke<VisionStatus>("set_vision_settings", { enabled, model: model ?? null, dailyLimit: dailyLimit ?? null });
export const visionRetry = () => invoke<VisionStatus>("vision_retry");
/** Opens with the default app. For a vault zip (M9) a temporary decrypted
 * copy is opened instead and its path returned. */
export const openPath = (path: string) => invoke<string | null>("open_path", { path });
/** (M9) Decrypt a vault zip to a temporary copy without opening it. */
export const vaultCopy = (path: string) => invoke<string>("vault_copy", { path });
export const getSecuritySettings = () => invoke<SecuritySettings>("get_security_settings");
/** The password goes to the OS keychain only; null = keep the current one. */
export const saveSecuritySettings = (settings: SecuritySettings, password: string | null) =>
  invoke<SecuritySettings>("save_security_settings", { settings, password });
export const revealPath = (path: string) => invoke<void>("reveal_path", { path });

export const listPending = () => invoke<PendingItem[]>("list_pending");
export const resolvePending = (id: number, decision: Decision) =>
  invoke<Resolution>("resolve_pending", { id, decision });
/** One batch for the whole selection, so a single undo restores all of it. */
export const resolvePendingBatch = (ids: number[], decision: Decision) =>
  invoke<BatchResult<Resolution>[]>("resolve_pending_batch", { ids, decision });
export const undoLast = () => invoke<UndoResult | null>("undo_last");
export const pickFolder = (start?: string | null) =>
  inTauri
    ? invoke<string | null>("pick_folder", { start: start ?? null })
    : // Dev bridge (browser): no native dialog, so ask for the path as text.
      Promise.resolve(window.prompt("폴더 경로를 입력하세요", start ?? "")?.trim() || null);
/** (0.11.2) A plan file (.json) to open in 정리하기. */
export const pickPlanFile = () =>
  inTauri
    ? invoke<string | null>("pick_plan_file")
    : Promise.resolve(window.prompt("제안 파일 경로를 입력하세요", "")?.trim() || null);
export const importPlan = (path: string) => invoke<PlanResult>("import_plan", { path });
/** UNC path, remote drive or SMB/NFS mount → default kind "network". */
export const isNetworkPath = (path: string) => invoke<boolean>("is_network_path", { path });

export const getSettings = () => invoke<Settings>("get_settings");
export const checkRules = (text: string) => invoke<RulesCheck>("check_rules", { text });
export const saveSettings = (args: SaveSettingsArgs) => invoke<Status>("save_settings", { args });

export const getAiSettings = () => invoke<AiSettings>("get_ai_settings");
/** apiKey / embedApiKey (optional) are written to the OS keychain only. */
export const saveAiSettings = (settings: AiSettings, apiKey: string | null, embedApiKey: string | null = null) =>
  invoke<AiSettings>("save_ai_settings", { settings, apiKey, embedApiKey });
export const deleteApiKey = (keyRef: string) => invoke<AiSettings>("delete_api_key", { keyRef });
export const testAi = () => invoke<string>("test_ai");
export const testEmbed = () => invoke<string>("test_embed");
export const apiKeyStored = (keyRef: string) => invoke<boolean>("api_key_stored", { keyRef });

export const listLearn = () => invoke<LearnSuggestion[]>("list_learn");
export const acceptLearn = (key: string) => invoke<void>("accept_learn", { key });
export const dismissLearn = (key: string) => invoke<void>("dismiss_learn", { key });

/** (M14) Send the copies not kept to the trash (one batch; only from "적용"). */
export const removeEmptyFolders = (paths: string[]) =>
  invoke<EmptyRemoveResult>("remove_empty_folders", { paths });
export const trashDuplicates = (groups: DupTrash[]) => invoke<TrashResult>("trash_duplicates", { groups });
/** (M14) Open the OS trash ("휴지통 열기"). */
export const openTrash = () => invoke<string | null>("open_trash");

export const reportRoots = () => invoke<string[]>("report_roots");
/** (M11) The "모으기" root `path` is in (organizing there re-moves results). */
export const organizeTarget = (path: string) => invoke<string | null>("organize_target", { path });
export const buildReport = (path: string, duplicates: boolean) =>
  invoke<Report>("build_report", { path, duplicates });
export const planRules = (path: string, recursive: boolean, protect: string[]) =>
  invoke<PlanResult>("plan_rules", { path, recursive, protect });
export const planAi = (path: string, protect: string[]) => invoke<PlanResult>("plan_ai", { path, protect });
/** (M19) Organize roots ("모으기" targets) the 정리하기 tab can review. */
export const reviewRoots = () => invoke<string[]>("review_roots");
/** (M19) "정리 위치 점검": merge split folders, fold small ones, place loose files (AI only with useAi). Nothing moves. */
export const planReview = (path: string, useAi: boolean, protect: string[]) =>
  invoke<ReviewResult>("plan_review", { path, useAi, protect });
/** (0.16.0) "정리 위치 새로 짜기": every customer file into its customer folder by kind, split folders merged, the rest by the rules. Offline; nothing moves. */
/** (0.16.1) "정리 위치 목록 내보내기": one JSON file (Downloads) describing the organize root. Nothing moves. */
export const exportListing = (path: string, protect: string[]) =>
  invoke<Listing>("export_listing", { path, protect });
export const planRebuild = (path: string, protect: string[]) =>
  invoke<ReviewResult>("plan_rebuild", { path, protect });
// ── M10 work context ──
export const getCurateSettings = () => invoke<CurateSettings>("get_curate_settings");
export const saveCurateSettings = (settings: CurateSettings) =>
  invoke<CurateSettings>("save_curate_settings", { settings });
/** (M12) Sub-folders are whole items: no "include sub-folders" switch. */
export const curateEstimate = (path: string) => invoke<CurateEstimate>("curate_estimate", { path });
/** AI analysis → saved plan + preview. Nothing moves. */
export const planContext = (path: string, protect: string[]) =>
  invoke<PlanResult>("plan_context", { path, protect });
/** (0.12.0) "모든 감시 폴더 훑기": cost of one plan over every watch folder. */
export const curateEstimateAll = () => invoke<CurateEstimate>("curate_estimate_all");
/** (0.12.0) One work-context plan over every watch folder (existing folders reused). Nothing moves. */
export const planContextAll = (protect: string[]) => invoke<PlanResult>("plan_context_all", { protect });
/** (M12) "이 폴더는 파일별로 나눠서": re-analyze a folder item's files. */
export const splitContextFolder = (id: number, moveId: number, selected: number[]) =>
  invoke<ContextEdit>("split_context_folder", { id, moveId, selected });
/** (0.11.3) Place 미분류 items: the AI's guess or 기타/미분류/{종류} (nothing moves). */
export const settleContextItems = (id: number, how: "guess" | "by_kind", moveIds: number[] | null, selected: number[]) =>
  invoke<ContextEdit>("settle_context_items", { id, how, moveIds, selected });
export const customerOverview = () => invoke<CustomerStat[]>("customer_overview");
export const customerNames = () => invoke<string[]>("customer_names");
export const editContextMove = (id: number, moveId: number, edit: MoveEdit, selected: number[]) =>
  invoke<ContextEdit>("edit_context_move", { id, moveId, edit, selected });
export const applyContextSuggestions = (suggestions: ContextSuggestion[]) =>
  invoke<CurateSettings>("apply_context_suggestions", { suggestions });
export const extractContext = () => invoke<ContextCandidates>("extract_context");
export const contextGroups = () => invoke<[string, string][]>("context_groups");
/** (M16) Natural-language command → understood + files + saved plan. Nothing moves. */
export const runCommand = (text: string, rulesOnly = false) =>
  invoke<CommandResult>("run_command", { text, rulesOnly });
export const previewPlan = (id: number, ids: number[]) => invoke<Preview>("preview_plan", { id, ids });
/** Moves files. Only call from an explicit user confirmation. */
export const applyPlan = (id: number, ids: number[], protect: string[]) =>
  invoke<ApplyResult>("apply_plan", { id, ids, protect });
export const listPlans = () => invoke<StoredPlan[]>("list_plans");
export const openPlan = (id: number) => invoke<PlanResult>("open_plan", { id });
/** (0.12.4) Forget an unapplied preview; nothing moves. */
export const discardPlan = (id: number) => invoke<boolean>("discard_plan", { id });

export const listBatches = (limit = 100) => invoke<BatchSummary[]>("list_batches", { limit });
export const batchMoves = (batchId: string) => invoke<MoveLogEntry[]>("batch_moves", { batchId });
export const undoBatch = (batchId: string) => invoke<UndoResult>("undo_batch", { batchId });
/** (0.18.0) Files Tidy moved matching `query` (empty = most recent), with where each is now. */
export const findMoved = (query: string, limit = 30) => invoke<FoundMove[]>("find_moved", { query, limit });
/** (0.18.0) "어느 고객사?" answer → the folder to move to (remember = alias the log's name). */
export const answerCustomer = (id: number, customer: string, remember: boolean) =>
  invoke<string>("answer_customer", { id, customer, remember });
/** (0.18.0) Put one moved file back where it was. */
export const undoMove = (id: number) => invoke<UndoResult>("undo_move", { id });
/** Bulk undo of the last N seconds (autoOnly = rule/AI moves only). */
export const countMovesSince = (sinceSecsAgo: number, autoOnly: boolean) =>
  invoke<number>("count_moves_since", { sinceSecsAgo, autoOnly });
export const undoSince = (sinceSecsAgo: number, autoOnly: boolean) =>
  invoke<UndoResult>("undo_since", { sinceSecsAgo, autoOnly });

// M8: wizard, rule editor, folder tree.
export const wizardInfo = () => invoke<WizardInfo>("wizard_info");
/** watches null = the configured folders. exclusive = first-match counts. */
export const previewRules = (watches: WatchFolder[] | null, cards: RuleCard[], exclusive: boolean) =>
  invoke<PreviewReport>("preview_rules", { watches, cards, exclusive });
/** Writes config.toml + rules.toml and starts watching ("감시 시작"). */
export const finishOnboarding = (args: { watches: WatchFolder[]; starters: string[]; custom: RuleCard[] }) =>
  invoke<FinishResult>("finish_onboarding", { args });
export const rulesEditor = (text: string, preview: boolean) => invoke<EditorState>("rules_editor", { text, preview });
export const rulesFromCards = (text: string, cards: RuleCard[], preview: boolean) =>
  invoke<EditorState>("rules_from_cards", { text, cards, preview });
export const aiRuleDrafts = () => invoke<RuleDrafts>("ai_rule_drafts");
export const fsRoots = () => invoke<FsRoot[]>("fs_roots");
export const listDirs = (path: string) => invoke<DirEntry[]>("list_dirs", { path });
export const makeDir = (parent: string, name: string) => invoke<string>("make_dir", { parent, name });
export const openWizard = () => invoke<void>("open_wizard");
/** Files the user chose "무시" for; `unignore` puts one back under organizing. */
export const listIgnored = () => invoke<string[]>("list_ignored");
export const unignore = (path: string) => invoke<boolean>("unignore", { path });

// ── M11 home / help ──
export const watchOverview = (refresh = false) => invoke<Overview>("watch_overview", { refresh });
export const aboutInfo = () => invoke<AboutInfo>("about_info");
export const openUrl = (url: string) => invoke<void>("open_url", { url });
export const openFolder = (path: string) => invoke<void>("open_folder", { path });
export const checkUpdate = () => invoke<UpdateResult>("check_update");
/** "installing" (the app quits and restarts) or "opened" (download page/file opened). */
export const installUpdate = () => invoke<"installing" | "opened">("install_update");

// ── M13 ──
/** 홈 "오늘 한 일": moves since `since` (unix seconds, local midnight). */
export const todayMoves = (since: number, limit = 8) => invoke<TodaySummary>("today_moves", { since, limit });

// ── M18 NAS agents ──
export const nasList = () => invoke<NasState[]>("nas_list");
/** New password (keychain) + docker-compose.yml with it, saved to Downloads. */
export const nasCompose = (name: string, shares: string, volume: string) =>
  invoke<ComposeResult>("nas_compose", { name, shares, volume });
/** token null = the stored one (from "설치 파일 만들기"). */
export const nasConnect = (name: string, url: string, token: string | null) =>
  invoke<NasState>("nas_connect", { name, url, token });
export const nasRemove = (name: string) => invoke<void>("nas_remove", { name });
export const nasSetMaps = (name: string, maps: PathMapping[]) => invoke<void>("nas_set_maps", { name, maps });
export const nasSettings = (name: string) => invoke<AgentSettings>("nas_settings", { name });
export const nasSaveSettings = (name: string, settings: AgentSettings) =>
  invoke<AgentSettings>("nas_save_settings", { name, settings });
export const nasDirs = (name: string, path: string | null) => invoke<RemoteDir[]>("nas_dirs", { name, path });
/** (0.18.1) The long job running now, if any. */
export const currentJob = () => invoke<JobInfo | null>("current_job");
/** Configured NAS names only (no network). */
export const nasNames = () => invoke<string[]>("nas_names");
export const nasSearch = (query: string, limit = 30) => invoke<NasSearchResult>("nas_search", { query, limit });
export const nasPending = () => invoke<NasPendingList>("nas_pending");
export const nasResolve = (name: string, ids: number[], decision: Decision) =>
  invoke<NasResolution[]>("nas_resolve", { name, ids, decision });
export const nasBatches = (limit = 50) => invoke<NasBatchList>("nas_batches", { limit });
export const nasBatchMoves = (name: string, batchId: string) =>
  invoke<MoveLogEntry[]>("nas_batch_moves", { name, batchId });
export const nasUndo = (name: string, batchId: string) => invoke<UndoResult>("nas_undo", { name, batchId });
export const nasOrganizePreview = (name: string, path: string) =>
  invoke<OrganizePreview>("nas_organize_preview", { name, path });
/** Moves files on the NAS. Only from an explicit confirmation. */
export const nasOrganize = (name: string, path: string) => invoke<OrganizeResult>("nas_organize", { name, path });

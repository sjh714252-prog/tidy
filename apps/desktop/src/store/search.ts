import { create } from "zustand";
import * as ipc from "../ipc/commands";
import type { FolderHit, NasHit, SearchHit, SemanticStatus } from "../ipc/types";

interface SearchState {
  query: string;
  hits: SearchHit[];
  /** (0.21.0) Folders whose name has the words. */
  folders: FolderHit[];
  selected: number;
  loading: boolean;
  /** Waiting for the words + meaning results (after the word results). */
  semanticLoading: boolean;
  /** Mode of the results shown: words only, or words + meaning. */
  mode: "fts" | "hybrid" | null;
  natural: boolean;
  /** Why meaning did not take part. */
  note: string | null;
  semantic: SemanticStatus | null;
  error: string | null;
  /** (0.21.2) The index is being re-scanned: results may be missing. */
  indexNote: string | null;
  /** (0.21.2) Search again (index re-scan finished). */
  refresh: () => void;
  /** (M18) Results from connected NAS agents, listed after this PC's. */
  nasHits: NasHit[];
  nasLoading: boolean;
  /** NAS that did not answer ("사무실 NAS: 연결할 수 없습니다"). */
  nasErrors: string[];
  /** Configured NAS (names only). Without one the NAS is never asked. */
  nasNames: string[];
  loadNas: () => Promise<void>;
  /** The user stopped the running search (answers still on the way are dropped). */
  stopped: boolean;
  stop: () => void;
  /** (M12) Only this customer's folders ("" = everywhere). */
  customer: string;
  customers: string[];
  setCustomer: (c: string) => void;
  loadCustomers: () => Promise<void>;
  setQuery: (q: string) => void;
  move: (delta: number) => void;
  select: (i: number) => void;
  refreshSemantic: () => Promise<void>;
}

let generation = 0;
let ftsTimer: ReturnType<typeof setTimeout> | undefined;
let semTimer: ReturnType<typeof setTimeout> | undefined;
let nasTimer: ReturnType<typeof setTimeout> | undefined;
/** NAS answers over the network: asked once typing pauses. */
const NAS_DELAY_MS = 300;

/**
 * (0.21.0) What the list shows, in groups (SPEC §14.32): files whose name
 * matched, then folders whose name matched, then files where only the
 * body matched, then the NAS. Selection runs over all of them.
 */
export type Group = "name" | "folder" | "body" | "nas";
export type Row =
  | { group: "name" | "body"; kind: "file"; hit: SearchHit }
  | { group: "folder"; kind: "folder"; folder: FolderHit }
  | { group: "nas"; kind: "nas"; hit: NasHit };

export const GROUP_LABEL: Record<Group, string> = {
  name: "파일 이름",
  folder: "폴더",
  body: "내용에만 있음",
  nas: "NAS",
};

const inName = (h: SearchHit) => h.matchedIn === "name" || h.matchedIn === "both" || h.matchedIn === "filter";

export function rows(s: { hits: SearchHit[]; folders: FolderHit[]; nasHits: NasHit[] }): Row[] {
  return [
    ...s.hits.filter(inName).map((hit): Row => ({ group: "name", kind: "file", hit })),
    ...s.folders.map((folder): Row => ({ group: "folder", kind: "folder", folder })),
    ...s.hits.filter((h) => !inName(h)).map((hit): Row => ({ group: "body", kind: "file", hit })),
    ...s.nasHits.map((hit): Row => ({ group: "nas", kind: "nas", hit })),
  ];
}

/** Path of a row (NAS: its NAS path). */
export const rowPath = (r: Row) => (r.kind === "folder" ? r.folder.path : r.hit.path);

export function isNasHit(h: SearchHit | NasHit): h is NasHit {
  return "nas" in h;
}

/** Words answer at once; meaning (an embedding request) once typing pauses. */
const FTS_DELAY_MS = 120;
const SEMANTIC_DELAY_MS = 450;

export const useSearch = create<SearchState>((set, get) => ({
  query: "",
  hits: [],
  folders: [],
  selected: 0,
  loading: false,
  semanticLoading: false,
  mode: null,
  natural: false,
  note: null,
  semantic: null,
  error: null,
  indexNote: null,
  nasHits: [],
  nasLoading: false,
  nasErrors: [],
  nasNames: [],
  stopped: false,
  customer: "",
  customers: [],
  setCustomer: (customer) => {
    set({ customer });
    get().setQuery(get().query);
  },
  loadNas: async () => {
    try {
      set({ nasNames: await ipc.nasNames() });
    } catch {
      set({ nasNames: [] });
    }
  },
  stop: () => {
    ++generation;
    clearTimeout(ftsTimer);
    clearTimeout(semTimer);
    clearTimeout(nasTimer);
    const busy = get().loading || get().semanticLoading || get().nasLoading;
    // The app stops it too: left running, it held up the next search.
    if (get().loading || get().semanticLoading) void ipc.stopSearch().catch(() => {});
    set({ loading: false, semanticLoading: false, nasLoading: false, stopped: busy });
  },
  loadCustomers: async () => {
    try {
      const customers = await ipc.customerNames();
      set({ customers });
      if (get().customer && !customers.includes(get().customer)) get().setCustomer("");
    } catch {
      // No dictionary / store: no filter offered.
    }
  },
  setQuery: (query) => {
    const customer = get().customer || null;
    set({ query, stopped: false });
    clearTimeout(ftsTimer);
    clearTimeout(semTimer);
    clearTimeout(nasTimer);
    const gen = ++generation;
    if (!query.trim()) {
      set({ hits: [], folders: [], selected: 0, loading: false, semanticLoading: false, error: null, mode: null, note: null, indexNote: null, nasHits: [], nasLoading: false, nasErrors: [] });
      return;
    }
    // Customer folders are this PC's; with that filter the NAS is not asked.
    // No NAS set up (설정 › NAS): never asked, nothing shown about it.
    if (customer || !get().nasNames.length) set({ nasHits: [], nasErrors: [], nasLoading: false });
    else
      nasTimer = setTimeout(async () => {
        if (gen !== generation) return;
        set({ nasLoading: true });
        try {
          const r = await ipc.nasSearch(query, 30);
          if (gen === generation) set({ nasHits: r.hits, nasErrors: r.errors, nasLoading: false });
        } catch {
          if (gen === generation) set({ nasHits: [], nasErrors: [], nasLoading: false });
        }
      }, NAS_DELAY_MS);
    // Responses of an older query (or a word answer arriving after the
    // meaning answer) are dropped.
    let merged = false;
    ftsTimer = setTimeout(async () => {
      if (gen !== generation) return;
      set({ loading: true });
      try {
        const hits = await ipc.search(query, 50, customer);
        if (gen === generation && !merged) set({ hits, selected: 0, loading: false, error: null, mode: "fts" });
        // (0.21.2) Gone files were dropped / the index is catching up.
        void ipc
          .searchIndexState()
          .then((s) => {
            if (gen !== generation) return;
            const gone = s.pruned ? `없어진 파일 ${s.pruned}개 뺌` : "";
            set({
              indexNote: s.indexing
                ? `${gone ? gone + " · " : ""}인덱스 새로 훑는 중 — 끝나면 다시 찾음`
                : gone || null,
            });
          })
          .catch(() => {});
      } catch (e) {
        if (gen === generation && !merged) set({ hits: [], loading: false, error: String(e) });
      }
      // Folders after the words (one search at a time in the app).
      if (gen !== generation) return;
      try {
        const folders = await ipc.searchFolders(query, 30, customer);
        if (gen === generation) set({ folders });
      } catch {
        if (gen === generation) set({ folders: [] });
      }
    }, FTS_DELAY_MS);
    if (get().semantic?.state === "off") return;
    semTimer = setTimeout(async () => {
      if (gen !== generation) return;
      set({ semanticLoading: true });
      try {
        const r = await ipc.searchSemantic(query, 50, customer);
        if (gen !== generation) return;
        merged = true;
        const was = rows(get())[get().selected];
        const keep = was ? rowPath(was) : undefined;
        const at = keep ? rows({ ...get(), hits: r.hits }).findIndex((x) => rowPath(x) === keep) : -1;
        set({
          hits: r.hits,
          selected: at >= 0 ? at : 0,
          mode: r.mode,
          natural: r.natural,
          note: r.note,
          loading: false,
          semanticLoading: false,
          error: null,
        });
      } catch (e) {
        // Word results stay; meaning just did not take part.
        if (gen === generation) set({ semanticLoading: false, note: String(e) });
      }
    }, SEMANTIC_DELAY_MS);
  },
  refresh: () => {
    const { query, selected } = get();
    if (!query.trim()) return;
    get().setQuery(query);
    set({ selected });
  },
  move: (delta) => {
    const { selected } = get();
    const n = rows(get()).length;
    if (!n) return;
    set({ selected: (selected + delta + n) % n });
  },
  select: (i) => set({ selected: i }),
  refreshSemantic: async () => {
    try {
      set({ semantic: await ipc.semanticStatus() });
    } catch {
      set({ semantic: null });
    }
  },
}));

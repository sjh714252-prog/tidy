import { Fragment, useEffect, useRef } from "react";
import { hideCurrentWindow, inTauri } from "../ipc/transport";
import * as ipc from "../ipc/commands";
import { onFocusSearch, onStatus } from "../ipc/events";
import { GROUP_LABEL, isNasHit, rows as listRows, useSearch, type Row } from "../store/search";
import { Highlight } from "../components/Highlight";
import { formatSize, formatTime } from "../components/format";

const MATCH_LABEL = { name: "이름", content: "본문", both: "이름+본문", filter: "필터", semantic: "의미" } as const;

const pct = (x: number) => `${Math.round(x * 100)}%`;

type Edge = "East" | "South" | "SouthEast" | "West" | "SouthWest";

/** (0.21.0) Drag an edge / the corner to resize the (borderless) window. */
async function resizeFrom(edge: Edge, e: React.MouseEvent) {
  if (!inTauri || e.button !== 0) return;
  e.preventDefault();
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().startResizeDragging(edge);
}

/** Dragging the bottom bar moves the window. */
async function moveWindow(e: React.MouseEvent) {
  if (!inTauri || e.button !== 0 || (e.target as HTMLElement).closest("button")) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().startDragging();
}

/**
 * Global-hotkey search (SPEC §5.6, §9.2). Keyboard only:
 * ↑/↓ select · Enter open · Ctrl+Enter open folder · Esc stop / clear / hide.
 * The ✕ button closes it; "중단" stops a search still running.
 */
export function SearchWindow() {
  const {
    query,
    hits: pcHits,
    folders,
    nasHits,
    nasLoading,
    nasErrors,
    selected,
    loading,
    semanticLoading,
    mode,
    natural,
    note,
    indexNote,
    refresh,
    semantic,
    error,
    setQuery,
    move,
    select,
    refreshSemantic,
    customer,
    customers,
    setCustomer,
    loadCustomers,
    loadNas,
    stop,
    stopped,
  } = useSearch();
  const input = useRef<HTMLInputElement>(null);
  const listEl = useRef<HTMLUListElement>(null);

  useEffect(() => {
    const focus = () => {
      input.current?.focus();
      input.current?.select();
    };
    focus();
    void refreshSemantic();
    void loadCustomers();
    void loadNas();
    // (0.21.2) An index re-scan finished: search again, so files found at
    // their new place show up without retyping.
    const unStatus = onStatus(() => {
      if (useSearch.getState().indexNote?.includes("훑는 중"))
        void ipc.searchIndexState().then((s) => {
          if (!s.indexing && useSearch.getState().indexNote?.includes("훑는 중")) refresh();
        });
    });
    const un = onFocusSearch(() => {
      focus();
      void refreshSemantic();
      void loadCustomers();
      void loadNas();
    });
    return () => {
      void un.then((f) => f());
      void unStatus.then((f) => f());
    };
  }, []);

  useEffect(() => {
    listEl.current?.querySelector<HTMLElement>(`[data-i="${selected}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const list = listRows({ hits: pcHits, folders, nasHits });
  const row: Row | undefined = list[selected];
  /** The file shown on the right (a folder row has none). */
  const current = row && row.kind !== "folder" ? row.hit : undefined;
  const folder = row?.kind === "folder" ? row.folder : undefined;
  /** NAS results open through the PC's own path to the share (설정 › NAS). */
  const target = folder ? folder.path : current ? (isNasHit(current) ? current.localPath : current.path) : null;
  const nameCount = list.filter((r) => r.group === "name").length;
  const bodyCount = list.filter((r) => r.group === "body").length;
  const busy = loading || semanticLoading || nasLoading;
  /** Closing also stops what is still running (answers are dropped). */
  const hide = () => {
    stop();
    void hideCurrentWindow();
  };
  const open = async (inFolder: boolean) => {
    if (!row) return;
    if (!target) {
      alert("이 PC에서 NAS 폴더로 가는 경로를 모릅니다. 설정 › NAS에서 'PC에서 보는 경로'를 정해 주세요.");
      return;
    }
    try {
      // A folder row: Enter opens the folder, Ctrl+Enter shows it in its parent.
      if (inFolder) await ipc.revealPath(target);
      else await ipc.openPath(target);
      hide();
    } catch (e) {
      const msg = String(e);
      // (0.21.1) Gone since it was indexed: search again (the app drops
      // it from the index) and say why it vanished from the list.
      if (msg.includes("찾을 수 없음: ")) {
        setQuery(query);
        alert(`${msg.replace(/^Error: /, "")}\n\n목록을 새로 고쳤습니다.`);
      } else {
        alert(msg);
      }
    }
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      move(1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      move(-1);
    } else if (e.key === "Enter") {
      e.preventDefault();
      void open(e.ctrlKey || e.metaKey);
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (busy) stop();
      else if (query) setQuery("");
      else hide();
    }
  };

  return (
    <div className="search" onKeyDown={onKey}>
      <div className="search-bar">
      <input
        ref={input}
        className="search-input"
        placeholder={
          semantic?.state === "ready"
            ? "검색어 또는 질문 (예: 작년 통신 요금 고지서) · ext:pdf · in:~/Documents · after:2026-09"
            : "검색어 · ext:pdf · in:~/Documents · after:2026-09 · size:>10mb · type:doc"
        }
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        spellCheck={false}
        autoFocus
      />
        {customers.length > 0 && (
          <select
            className="customer-filter"
            aria-label="고객사"
            data-testid="customer-filter"
            title="고객사 폴더 안에서만 찾습니다"
            value={customer}
            onChange={(e) => {
              setCustomer(e.target.value);
              input.current?.focus();
            }}
          >
            <option value="">모든 고객사</option>
            {customers.map((c) => (
              <option key={c} value={c}>
                {c}
              </option>
            ))}
          </select>
        )}
        <button
          type="button"
          className="search-close"
          data-testid="search-close"
          aria-label="닫기"
          title="닫기 (Esc를 한 번 더)"
          onClick={hide}
        >
          ✕
        </button>
      </div>
      <div className="search-body">
        <ul className="results" ref={listEl}>
          {list.map((r, i) => {
            const head =
              i === 0 || list[i - 1]?.group !== r.group ? (
                <li className="group-head" data-testid={`group-${r.group}`} aria-hidden>
                  {r.group === "name" && r.hit.matchedIn === "filter" ? "파일" : GROUP_LABEL[r.group]}
                  <span className="count">
                    {r.group === "name" ? nameCount : r.group === "folder" ? folders.length : r.group === "body" ? bodyCount : nasHits.length}
                  </span>
                </li>
              ) : null;
            if (r.kind === "folder") {
              const f = r.folder;
              return (
                <Fragment key={`dir:${f.path}`}>
                  {head}
                  <li
                    data-i={i}
                    data-kind="folder"
                    className={i === selected ? "sel" : ""}
                    onMouseEnter={() => select(i)}
                    onDoubleClick={() => void open(false)}
                  >
                    <div className="r-name">
                      <span className="r-icon" aria-label="폴더">📁</span>
                      <Highlight text={f.nameHighlight} />
                      <span className="tag">파일 {f.files.toLocaleString()}</span>
                    </div>
                    <div className="r-dir">{f.path.slice(0, f.path.length - f.name.length - 1)}</div>
                  </li>
                </Fragment>
              );
            }
            const h = r.hit;
            return (
              <Fragment key={isNasHit(h) ? `nas:${h.nas}:${h.path}` : h.path}>
                {head}
                <li
                  data-i={i}
                  data-kind="file"
                  data-nas={isNasHit(h) ? h.nas : undefined}
                  className={i === selected ? "sel" : ""}
                  onMouseEnter={() => select(i)}
                  onDoubleClick={() => void open(false)}
                >
                  <div className="r-name">
                    <span className="r-icon" aria-label="파일">📄</span>
                    <Highlight text={h.nameHighlight} />
                    {isNasHit(h) && (
                      <span className="tag nas" data-testid="nas-badge" title="NAS가 직접 찾은 파일">
                        NAS · {h.nas}
                      </span>
                    )}
                    {h.matchedIn === "semantic" && (
                      <span className="tag sem" title="단어는 없지만 뜻이 가까운 파일">
                        의미 {h.similarity != null ? pct(h.similarity) : ""}
                      </span>
                    )}
                    {h.ocr && (
                      <span className="tag sem" data-testid="ocr-badge" title="사진·스캔 속 글자를 읽어 찾은 파일">
                        사진 속 글자
                      </span>
                    )}
                    {h.vision && (
                      <span className="tag sem" data-testid="vision-badge" title="AI가 사진 내용을 보고 붙인 설명으로 찾은 파일">
                        사진 설명
                      </span>
                    )}
                    {h.vault && (
                      <span className="tag lock" data-testid="lock-badge" title="암호화 보관 파일 — 열면 임시 사본으로 풀어 엽니다">
                        🔒
                      </span>
                    )}
                    {!h.vault && h.pii && (
                      <span className="tag warn" title={`개인정보: ${h.pii} — 암호화되지 않음`}>
                        개인정보
                      </span>
                    )}
                    {!h.exists && <span className="tag warn">없음</span>}
                  </div>
                  <div className="r-dir">{isNasHit(h) && h.localPath ? h.localPath.slice(0, h.localPath.length - h.name.length - 1) || h.dir : h.dir}</div>
                </li>
              </Fragment>
            );
          })}
          {!list.length && query.trim() && !busy && (
            <li className="empty" data-testid="search-empty">
              {error ? `오류: ${error}` : stopped ? "검색을 멈췄습니다 — 검색어를 고치면 다시 찾습니다" : "결과 없음"}
            </li>
          )}
        </ul>
        <aside className="preview">
          {folder ? (
            <>
              <h3>
                📁 <Highlight text={folder.nameHighlight} />
              </h3>
              <p className="muted">{folder.path}</p>
              <p className="muted" data-testid="folder-note">
                폴더 · 안의 파일 {folder.files.toLocaleString()}개 · 최근 {formatTime(folder.mtime)}
              </p>
              <div className="actions">
                <button onClick={() => void open(false)}>폴더 열기 ⏎</button>
                <button onClick={() => void open(true)}>위 폴더에서 보기 Ctrl+⏎</button>
                <button onClick={() => void navigator.clipboard.writeText(folder.path)}>경로 복사</button>
              </div>
            </>
          ) : current ? (
            <>
              <h3>
                <Highlight text={current.nameHighlight} />
              </h3>
              <p className="muted">{target ?? current.path}</p>
              {isNasHit(current) && (
                <p className="muted small" data-testid="nas-note">
                  NAS({current.nas})에 있는 파일{current.localPath ? "" : ` · NAS 경로 ${current.path}`}
                </p>
              )}
              {current.vault && (
                <p className="small" data-testid="lock-note">
                  🔒 암호화 보관 파일{current.pii ? ` · 개인정보: ${current.pii}` : ""}. 열기를 누르면 보관 비밀번호로 임시
                  사본을 풀어 열고, 임시 사본은 잠시 뒤 지웁니다.
                </p>
              )}
              {!current.vault && current.pii && <p className="warn small">개인정보: {current.pii} (암호화되지 않음)</p>}
              <p className="muted">
                {formatSize(current.size)} · {formatTime(current.mtime)} · {MATCH_LABEL[current.matchedIn]}
                {current.similarity != null && ` · 유사도 ${pct(current.similarity)}`}
              </p>
              {current.matchedIn === "semantic" && current.snippet && (
                <p className="muted small">단어는 일치하지 않지만 내용의 뜻이 질의와 가깝습니다</p>
              )}
              {current.snippet ? (
                <blockquote className="snippet">
                  <Highlight text={current.snippet} />
                </blockquote>
              ) : (
                <p className="muted">
                  {current.matchedIn === "semantic"
                    ? "단어는 일치하지 않지만 내용의 뜻이 질의와 가깝습니다"
                    : current.textStatus === "ok"
                      ? "본문 일치 없음"
                      : `본문 없음 (${current.textStatus})`}
                </p>
              )}
              <div className="actions">
                <button onClick={() => void open(false)}>열기 ⏎</button>
                <button onClick={() => void open(true)}>폴더 열기 Ctrl+⏎</button>
                <button onClick={() => void navigator.clipboard.writeText(target ?? current.path)}>경로 복사</button>
              </div>
            </>
          ) : (
            <p className="muted">
              ↑↓ 선택 · Enter 열기 · Ctrl+Enter 폴더 열기 · Esc {busy ? "검색 중단" : query ? "지우기" : "닫기"}
            </p>
          )}
        </aside>
      </div>
      <footer className="search-foot muted" onMouseDown={(e) => void moveWindow(e)} title="끌어서 창 옮기기">
        <span>
          {loading
            ? "검색 중…"
            : list.length
              ? `파일 ${pcHits.length}건${folders.length ? ` · 폴더 ${folders.length}개` : ""}`
              : ""}
          {nasHits.length > 0 && ` · NAS ${nasHits.length}건`}
          {nasLoading && " · NAS 찾는 중…"}
          {indexNote && !loading && (
            <span data-testid="index-note" title="탐색기에서 옮기거나 지운 파일은 인덱스에서 빼고, 새 자리는 다시 훑어 찾습니다">
              {" "}
              · {indexNote}
            </span>
          )}
          {stopped && !busy && <span data-testid="search-stopped">{list.length ? " · " : ""}검색 멈춤</span>}
          {busy && (
            <button type="button" className="link search-stop" data-testid="search-stop" onClick={stop} title="Esc">
              중단
            </button>
          )}
          {nasErrors.length > 0 && (
            <span className="warn" title={nasErrors.join("\n")}>
              {" "}
              · NAS 응답 없음
            </span>
          )}
        </span>
        <span className="search-mode" data-mode={mode ?? ""}>
          {semanticLoading
            ? "의미 분석 중…"
            : note
              ? note
              : mode === "hybrid"
                ? `단어+의미${natural ? " (질문형)" : ""}`
                : semantic?.state === "ready"
                  ? `의미검색 켜짐 · ${semantic.detail ?? ""} · ${semantic.embedded}/${semantic.files}`
                  : semantic?.state === "unavailable"
                    ? "의미검색 일시 중단 — 단어 검색만"
                    : "단어 검색"}
        </span>
      </footer>
      {/* (0.21.0) Borderless window: these edges resize it. */}
      <div className="grip grip-e" onMouseDown={(e) => void resizeFrom("East", e)} />
      <div className="grip grip-w" onMouseDown={(e) => void resizeFrom("West", e)} />
      <div className="grip grip-s" onMouseDown={(e) => void resizeFrom("South", e)} />
      <div className="grip grip-sw" onMouseDown={(e) => void resizeFrom("SouthWest", e)} />
      <div className="grip grip-se" data-testid="search-grip" title="끌어서 크기 바꾸기" onMouseDown={(e) => void resizeFrom("SouthEast", e)} />
    </div>
  );
}

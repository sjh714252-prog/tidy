//! FTS5 search over the index (SPEC §5.6).
//!
//! Terms are routed by length (docs/fts-tokenizer.md): terms of three or
//! more characters hit `files_fts` (trigram: substring matching, so
//! `과금내역` finds `KT과금내역서.xlsx`), shorter terms hit `files_fts_word`
//! (unicode61) as prefix queries (`과금*`), because a trigram index cannot
//! answer a query shorter than three characters. Ranking is BM25 with the
//! file name weighted 3× the body.

use std::path::Path;

use rusqlite::types::Value;
use rusqlite::OptionalExtension;
use serde::Serialize;

use super::query::Query;
use crate::store::{FileRecord, Store, StoreError};

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub limit: usize,
    /// Markers around matched text in `snippet` / `name_highlight`.
    pub mark_start: String,
    pub mark_end: String,
    /// Approximate snippet length in tokens (FTS5 `snippet()` argument).
    pub snippet_tokens: u32,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            limit: 50,
            mark_start: "[".into(),
            mark_end: "]".into(),
            snippet_tokens: 24,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchedIn {
    Name,
    Content,
    Both,
    /// Filter-only query (no terms): nothing to highlight.
    Filter,
    /// Found by meaning only (semantic search), no word matched.
    Semantic,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    #[serde(flatten)]
    pub file: FileRecord,
    pub matched_in: MatchedIn,
    /// File name with matches marked.
    pub name_highlight: String,
    /// Body excerpt around the first match (empty if the body did not match).
    pub snippet: String,
    /// Lower is better (FTS5 bm25; hybrid results: minus the fused score).
    pub rank: f64,
    /// Cosine similarity to the query when semantic search ranked it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub similarity: Option<f32>,
}

/// Minimum term length (in characters) the trigram index can answer.
pub const TRIGRAM_MIN_CHARS: usize = 3;

const FILE_COLS: &str = "f.id, f.path, f.root_id, f.name, f.ext, f.mime, f.size, f.mtime, \
                         f.hash, f.text_status, f.excerpt, f.indexed_at, f.pii_flags, \
                         f.pii_counts, f.vault, f.ocr, f.vision";

pub fn search(
    store: &Store,
    q: &Query,
    opts: &SearchOptions,
) -> Result<Vec<SearchHit>, StoreError> {
    let (long, short): (Vec<&str>, Vec<&str>) = q
        .terms
        .iter()
        .map(String::as_str)
        .partition(|t| t.chars().count() >= TRIGRAM_MIN_CHARS);
    let trigram_match =
        (!long.is_empty()).then(|| long.iter().map(|t| quote(t)).collect::<Vec<_>>().join(" "));
    let word_match = {
        let parts: Vec<String> = short
            .iter()
            .filter(|t| t.chars().any(char::is_alphanumeric))
            .map(|t| format!("{}*", quote(t)))
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    };

    let mut params: Vec<Value> = Vec::new();
    let mut sql = String::new();

    // Which FTS table drives the query (and provides snippet/highlight).
    let primary = match (&trigram_match, &word_match) {
        (Some(m), _) => Some(("files_fts", m.clone())),
        (None, Some(m)) => Some(("files_fts_word", m.clone())),
        (None, None) => None,
    };

    // (0.19.1) Rank first, mark afterwards. `snippet()`/`highlight()` read
    // and re-tokenize a file's whole text; in the ranking query SQLite ran
    // them for *every* match before sorting, so a common word ("사업자",
    // "사") over tens of thousands of indexed files took minutes per
    // keystroke. Now only the `limit` hits shown get them (SPEC §14.31).
    match &primary {
        Some((table, m)) => {
            // (0.19.1) Order shown (SPEC §14.31): files whose *name* has
            // every term first, then by how high their folder is in its
            // watch folder / organized root (shallow first), then BM25.
            // Substring, like the trigram index (also for short terms:
            // `등록` is inside `사업자등록증` though not a word prefix).
            let mut name_hit = Vec::new();
            for t in q
                .terms
                .iter()
                .filter(|t| t.chars().any(char::is_alphanumeric))
            {
                name_hit.push("instr(lower(f.name), lower(?)) > 0");
                params.push(t.clone().into());
            }
            if name_hit.is_empty() {
                name_hit.push("0");
            }
            let name_hit = name_hit.join(" AND ");
            let sep = std::path::MAIN_SEPARATOR.to_string();
            sql.push_str(&format!(
                "SELECT {FILE_COLS}, bm25({table}, 3.0, 1.0) AS rank, \
                 ({name_hit}) AS name_hit, \
                 (length(f.path) - length(replace(f.path, ?, ''))) \
                   - COALESCE(length(r.path) - length(replace(r.path, ?, '')), 0) AS depth \
                 FROM {table} JOIN files f ON f.id = {table}.rowid \
                 LEFT JOIN roots r ON r.id = f.root_id WHERE {table} MATCH ?"
            ));
            params.push(sep.clone().into());
            params.push(sep.into());
            params.push(m.clone().into());
            if *table == "files_fts" {
                if let Some(w) = &word_match {
                    sql.push_str(
                        " AND f.id IN (SELECT rowid FROM files_fts_word WHERE files_fts_word MATCH ?)",
                    );
                    params.push(w.clone().into());
                }
            }
        }
        None => {
            sql.push_str(&format!(
                "SELECT {FILE_COLS}, 0.0 AS rank FROM files f WHERE 1"
            ));
        }
    }

    push_filters(q, &mut sql, &mut params)?;

    sql.push_str(if primary.is_some() {
        " ORDER BY name_hit DESC, depth, rank, f.mtime DESC LIMIT ?"
    } else {
        " ORDER BY f.mtime DESC LIMIT ?"
    });
    params.push((opts.limit as i64).into());

    let ranked: Vec<(FileRecord, f64)> = {
        let mut stmt = store.conn().prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(params), |r| {
            Ok((crate::store::file_from_row(r)?, r.get::<_, f64>(17)?))
        })?;
        rows.collect::<Result<_, _>>()?
    };

    let Some((table, m)) = &primary else {
        return Ok(ranked
            .into_iter()
            .map(|(file, rank)| SearchHit {
                name_highlight: file.name.clone(),
                file,
                matched_in: MatchedIn::Filter,
                snippet: String::new(),
                rank,
                similarity: None,
            })
            .collect());
    };

    // One row by rowid: FTS5 answers `MATCH ... AND rowid = ?` directly.
    // Long texts (logs up to `max_text_chars`) are excerpted here instead:
    // `snippet()` would tokenize all of them.
    let mut mark = store.conn().prepare(&format!(
        "SELECT COALESCE(highlight({table}, 0, ?1, ?2), ''), \
                CASE WHEN length(CAST(f.content AS BLOB)) > ?6 THEN NULL \
                     ELSE COALESCE(snippet({table}, 1, ?1, ?2, '…', ?3), '') END, \
                length(CAST(f.content AS BLOB)) > ?6 \
         FROM {table} JOIN files f ON f.id = {table}.rowid \
         WHERE {table} MATCH ?4 AND {table}.rowid = ?5"
    ))?;
    let mut body = store
        .conn()
        .prepare("SELECT content FROM files WHERE id = ?1")?;
    let mut hits = Vec::with_capacity(ranked.len());
    for (file, rank) in ranked {
        let (name_highlight, snippet, long) = mark
            .query_row(
                rusqlite::params![
                    opts.mark_start,
                    opts.mark_end,
                    i64::from(opts.snippet_tokens),
                    m,
                    file.id,
                    LONG_TEXT_BYTES,
                ],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<bool>>(2)?.unwrap_or(false),
                    ))
                },
            )
            .optional()?
            .unwrap_or_default();
        let snippet = match snippet {
            Some(s) => s,
            None if long => {
                let text: Option<String> = body.query_row([file.id], |r| r.get(0))?;
                text.map(|t| excerpt(&t, &q.terms, opts))
                    .unwrap_or_default()
            }
            None => String::new(),
        };
        let name_highlight = if name_highlight.is_empty() {
            file.name.clone()
        } else {
            name_highlight
        };
        let in_name = name_highlight.contains(opts.mark_start.as_str());
        let in_body = snippet.contains(opts.mark_start.as_str());
        let matched_in = match (in_name, in_body) {
            (true, true) => MatchedIn::Both,
            (true, false) => MatchedIn::Name,
            // Hybrid case (false, false): the short term matched via the
            // word table only.
            (false, _) => MatchedIn::Content,
        };
        hits.push(SearchHit {
            file,
            matched_in,
            name_highlight,
            snippet: if in_body { snippet } else { String::new() },
            rank,
            similarity: None,
        });
    }
    Ok(hits)
}

/// Texts longer than this (bytes) get [`excerpt`] instead of FTS5 `snippet()`.
const LONG_TEXT_BYTES: i64 = 64 * 1024;

/// Characters of context before the first match in [`excerpt`].
const EXCERPT_BEFORE: usize = 40;

/// A `snippet()`-like excerpt of a long text, found by a plain
/// case-insensitive scan: the window around the first term found, every
/// term in it marked. Cheap where FTS5 would tokenize the whole text.
fn excerpt(text: &str, terms: &[String], opts: &SearchOptions) -> String {
    let needles: Vec<Vec<char>> = terms
        .iter()
        .map(|t| t.chars().flat_map(char::to_lowercase).collect::<Vec<_>>())
        .filter(|n| !n.is_empty() && n.iter().any(|c| c.is_alphanumeric()))
        .collect();
    if needles.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize, n: &[char]| {
        i + n.len() <= chars.len()
            && chars[i..i + n.len()]
                .iter()
                .zip(n)
                .all(|(c, n)| c.to_lowercase().eq(std::iter::once(*n)) || c == n)
    };
    let Some(first) = (0..chars.len()).find(|&i| needles.iter().any(|n| at(i, n))) else {
        return String::new();
    };
    let width = (opts.snippet_tokens as usize).max(4) * 6;
    let start = first.saturating_sub(EXCERPT_BEFORE);
    let end = (start + width).min(chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    let mut i = start;
    while i < end {
        if let Some(n) = needles.iter().filter(|n| at(i, n)).max_by_key(|n| n.len()) {
            out.push_str(&opts.mark_start);
            out.extend(&chars[i..i + n.len()]);
            out.push_str(&opts.mark_end);
            i += n.len();
        } else {
            let c = chars[i];
            out.push(if c.is_control() { ' ' } else { c });
            i += 1;
        }
    }
    if i < chars.len() {
        out.push('…');
    }
    out
}

/// Ids of all files passing `q`'s filters, or `None` when it has none
/// (semantic search scores only these).
pub(crate) fn filtered_ids(
    store: &Store,
    q: &Query,
) -> Result<Option<std::collections::HashSet<i64>>, StoreError> {
    let mut sql = String::from("SELECT f.id FROM files f WHERE 1");
    let mut params = Vec::new();
    push_filters(q, &mut sql, &mut params)?;
    if params.is_empty() {
        return Ok(None);
    }
    let mut stmt = store.conn().prepare(&sql)?;
    let ids = stmt
        .query_map(rusqlite::params_from_iter(params), |r| r.get::<_, i64>(0))?
        .collect::<Result<_, _>>()?;
    Ok(Some(ids))
}

/// `dir` + separator, canonical when it exists (stored paths are).
fn dir_prefix(dir: &std::path::Path) -> Result<String, StoreError> {
    let dir = dunce::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut prefix = dir
        .to_str()
        .ok_or_else(|| StoreError::NonUtf8Path(dir.clone()))?
        .to_string();
    if !prefix.ends_with(std::path::MAIN_SEPARATOR) {
        prefix.push(std::path::MAIN_SEPARATOR);
    }
    Ok(prefix)
}

pub(crate) fn push_filters(
    q: &Query,
    sql: &mut String,
    params: &mut Vec<Value>,
) -> Result<(), StoreError> {
    if !q.exts.is_empty() {
        let marks = vec!["?"; q.exts.len()].join(", ");
        sql.push_str(&format!(" AND f.ext IN ({marks})"));
        params.extend(q.exts.iter().map(|e| Value::from(e.clone())));
    }
    if let Some(dir) = &q.in_dir {
        let prefix = dir_prefix(dir)?;
        // substr() counts characters, not bytes (Korean paths!).
        sql.push_str(" AND substr(f.path, 1, ?) = ?");
        params.push((prefix.chars().count() as i64).into());
        params.push(prefix.into());
    }
    if !q.in_any.is_empty() {
        let mut parts = Vec::new();
        for dir in &q.in_any {
            let prefix = dir_prefix(dir)?;
            parts.push("substr(f.path, 1, ?) = ?");
            params.push((prefix.chars().count() as i64).into());
            params.push(prefix.into());
        }
        sql.push_str(&format!(" AND ({})", parts.join(" OR ")));
    }
    if let Some(t) = q.after {
        sql.push_str(" AND f.mtime >= ?");
        params.push(t.into());
    }
    if let Some(t) = q.before {
        sql.push_str(" AND f.mtime < ?");
        params.push(t.into());
    }
    if let Some(n) = q.min_size {
        sql.push_str(" AND f.size >= ?");
        params.push((n as i64).into());
    }
    if let Some(n) = q.max_size {
        sql.push_str(" AND f.size <= ?");
        params.push((n as i64).into());
    }
    Ok(())
}

/// FTS5 string literal: double quotes, inner quotes doubled.
fn quote(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

/// Convenience for callers that only have a path and want its row.
pub fn lookup(store: &Store, path: &Path) -> Result<Option<FileRecord>, StoreError> {
    store.get_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RootKind;
    use crate::store::{NewFile, TextStatus};

    /// An absolute root that looks like what the indexer stores on this OS
    /// (Windows paths carry a drive; `/r` would be rooted but driveless).
    fn root() -> std::path::PathBuf {
        if cfg!(windows) {
            std::path::PathBuf::from(r"C:\r")
        } else {
            std::path::PathBuf::from("/r")
        }
    }

    fn store_with(docs: &[(&str, &str)]) -> Store {
        store_at(docs)
    }

    /// Docs at relative paths (`a/b/x.txt`, name = last part).
    fn store_at(docs: &[(&str, &str)]) -> Store {
        let s = Store::open_in_memory().unwrap();
        let root = s
            .upsert_root(&root(), RootKind::Local, false, true)
            .unwrap();
        for (name, body) in docs {
            s.upsert_file(
                &NewFile {
                    path: name.split('/').fold(self::root(), |p, c| p.join(c)),
                    root_id: root,
                    name: name.rsplit('/').next().unwrap().to_string(),
                    ext: Path::new(name.rsplit('/').next().unwrap())
                        .extension()
                        .map(|e| e.to_string_lossy().into_owned()),
                    mime: None,
                    size: body.len() as u64,
                    mtime: 1_760_000_000,
                    ctime: None,
                    hash: None,
                    text_status: TextStatus::Ok,
                    excerpt: None,
                    content: (!body.is_empty()).then(|| body.to_string()),
                    pii: None,
                    ocr: None,
                    vision: None,
                    caption: None,
                },
                1,
            )
            .unwrap();
        }
        s
    }

    fn names(s: &Store, q: &str) -> Vec<String> {
        let mut v: Vec<String> = search(s, &Query::parse(q), &SearchOptions::default())
            .unwrap()
            .into_iter()
            .map(|h| h.file.name)
            .collect();
        v.sort();
        v
    }

    /// The cases from docs/fts-tokenizer.md that drove the hybrid design.
    #[test]
    fn korean_compounds_and_short_terms() {
        let s = store_with(&[
            ("KT과금내역서_2026-09.xlsx", "9월 인터넷 회선 과금 33,000원"),
            (
                "회의록_20261015.docx",
                "과금내역서는 매월 5일까지 제출한다.",
            ),
            ("사업제안서(최종).docx", "KT 과금 시스템 개선 제안"),
            ("분기 보고서 초안.pdf", "보고서를 임원진에게 공유함"),
        ]);
        // trigram: inside compounds, no spaces needed.
        assert_eq!(
            names(&s, "내역서"),
            ["KT과금내역서_2026-09.xlsx", "회의록_20261015.docx"]
        );
        assert_eq!(names(&s, "제안서"), ["사업제안서(최종).docx"]);
        // 2-char terms go to the unicode61 prefix path instead of returning nothing.
        assert_eq!(
            names(&s, "과금"),
            [
                "KT과금내역서_2026-09.xlsx",
                "사업제안서(최종).docx",
                "회의록_20261015.docx"
            ]
        );
        assert_eq!(
            names(&s, "KT"),
            ["KT과금내역서_2026-09.xlsx", "사업제안서(최종).docx"]
        );
        // Mixed lengths are ANDed across both tables.
        assert_eq!(names(&s, "과금 제안"), ["사업제안서(최종).docx"]);
        // Name matches outrank body-only matches.
        let hits = search(&s, &Query::parse("보고서"), &SearchOptions::default()).unwrap();
        assert_eq!(hits[0].file.name, "분기 보고서 초안.pdf");
        assert_eq!(hits[0].matched_in, MatchedIn::Both);
        assert!(hits[0].name_highlight.contains("[보고서]"));
        assert!(hits[0].snippet.contains("[보고서]"), "{}", hits[0].snippet);
    }

    #[test]
    fn quotes_and_punctuation_are_safe() {
        let s = store_with(&[("a\"b.txt", "has \"quotes\" and (parens) AND NOT OR")]);
        assert_eq!(names(&s, "\"quotes\""), ["a\"b.txt"]);
        assert_eq!(names(&s, "(parens)"), ["a\"b.txt"]);
        assert_eq!(names(&s, "AND"), ["a\"b.txt"]);
        assert_eq!(names(&s, "a\"b"), ["a\"b.txt"]);
        // Only punctuation in a short term: no word-table constraint, no error.
        assert_eq!(names(&s, "quotes .."), ["a\"b.txt"]);
    }

    #[test]
    fn filters_combine_with_terms() {
        let s = store_with(&[("a.pdf", "same body"), ("b.txt", "same body")]);
        assert_eq!(names(&s, "body ext:pdf"), ["a.pdf"]);
        assert_eq!(names(&s, "body type:doc"), ["a.pdf", "b.txt"]);
        assert_eq!(names(&s, "body after:2030"), Vec::<String>::new());
        assert_eq!(names(&s, "ext:txt"), ["b.txt"]);
        let inside = format!("in:\"{}\"", root().display());
        assert_eq!(names(&s, &inside), ["a.pdf", "b.txt"]);
        let other = format!("in:\"{}\"", root().with_file_name("other").display());
        assert_eq!(names(&s, &other), Vec::<String>::new());
    }
    /// (0.19.1) Long texts get a cheap excerpt around the match, with the
    /// same markers, instead of FTS5 `snippet()` over all of them.
    #[test]
    fn long_text_excerpt() {
        let mut body = "로그 INFO connection ok\n".repeat(4000);
        body.push_str("거래처 사업자등록번호 123-45-67890 확인");
        body.push_str(&" 끝".repeat(200));
        assert!(body.len() as i64 > LONG_TEXT_BYTES);
        let s = store_with(&[("agent.log", &body), ("짧은.txt", "사업자 정보")]);
        let hits = search(&s, &Query::parse("사업자"), &SearchOptions::default()).unwrap();
        assert_eq!(hits.len(), 2);
        let long = hits.iter().find(|h| h.file.name == "agent.log").unwrap();
        assert_eq!(long.matched_in, MatchedIn::Content);
        assert!(long.snippet.contains("[사업자]"), "{}", long.snippet);
        assert!(long.snippet.starts_with('…') && long.snippet.ends_with('…'));
        assert!(long.snippet.chars().count() < 400, "{}", long.snippet);
        // Short terms (word table) too, case-insensitively.
        let hits = search(&s, &Query::parse("info 거래"), &SearchOptions::default()).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(
            hits[0].snippet.contains("[INFO]") || hits[0].snippet.contains("[거래]"),
            "{}",
            hits[0].snippet
        );
    }

    /// (0.19.1) Many matches: only `limit` come back, best first, each
    /// with its own highlight.
    #[test]
    fn common_word_many_matches() {
        let docs: Vec<(String, String)> = (0..300)
            .map(|i| (format!("문서_{i}.txt"), format!("본문 {i} 사업자 내용")))
            .chain([("사업자등록증.pdf".to_string(), "사업자 사업자".to_string())])
            .collect();
        let refs: Vec<(&str, &str)> = docs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let s = store_with(&refs);
        let opts = SearchOptions {
            limit: 20,
            ..Default::default()
        };
        let hits = search(&s, &Query::parse("사업자"), &opts).unwrap();
        assert_eq!(hits.len(), 20);
        assert_eq!(hits[0].file.name, "사업자등록증.pdf");
        assert_eq!(hits[0].matched_in, MatchedIn::Both);
        assert!(hits.windows(2).all(|w| w[0].rank <= w[1].rank));
        assert!(hits[1..].iter().all(|h| h.snippet.contains("[사업자]")));
    }

    /// (0.19.1) A deadline already past stops the query with an
    /// "interrupted" error (the app's search time limit).
    #[test]
    fn deadline_interrupts() {
        let docs: Vec<(String, String)> = (0..2000)
            .map(|i| (format!("f{i}.txt"), format!("사업자 {i}")))
            .collect();
        let refs: Vec<(&str, &str)> = docs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let s = store_with(&refs);
        s.set_deadline(Some(std::time::Instant::now())).unwrap();
        let e = search(&s, &Query::parse("사업자"), &SearchOptions::default()).unwrap_err();
        assert!(e.is_interrupted(), "{e}");
        s.set_deadline(None).unwrap();
        assert_eq!(
            search(&s, &Query::parse("사업자"), &SearchOptions::default())
                .unwrap()
                .len(),
            50
        );
    }
    /// (0.19.1) Order: name matches first, then shallow folders, then BM25.
    #[test]
    fn name_first_then_shallow_folders() {
        let busy = "사업자 사업자 사업자 사업자 사업자 등록";
        let s = store_at(&[
            ("고객/가람/2026/깊은 사업자등록증.pdf", "등록증"),
            ("고객/사업자 사본.pdf", ""),
            ("본문만 많음.txt", busy),
            ("고객/가람/본문 깊음.txt", busy),
        ]);
        let hits = search(&s, &Query::parse("사업자"), &SearchOptions::default()).unwrap();
        let names: Vec<&str> = hits.iter().map(|h| h.file.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "사업자 사본.pdf",
                "깊은 사업자등록증.pdf",
                "본문만 많음.txt",
                "본문 깊음.txt"
            ]
        );
        // Short (word-table) terms too.
        let hits = search(&s, &Query::parse("사업자 등록"), &SearchOptions::default()).unwrap();
        assert_eq!(
            hits[0].file.name,
            "깊은 사업자등록증.pdf",
            "{:?}",
            hits.iter().map(|h| &h.file.name).collect::<Vec<_>>()
        );
    }
}

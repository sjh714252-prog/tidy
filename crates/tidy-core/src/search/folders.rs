//! (0.21.0) Folders whose *name* has the search words (SPEC §14.32).
//!
//! The index holds files only; a folder is known by the files under it.
//! Paths containing every term are read (a substring scan, cheap next to
//! FTS), and each ancestor folder below its watch folder / organized root
//! whose own name has every term becomes one hit. Every file under such a
//! folder has the words in its path, so the counts are complete.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use serde::Serialize;

use super::fts::push_filters;
use super::query::Query;
use crate::store::{Store, StoreError};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderHit {
    pub path: PathBuf,
    pub name: String,
    /// Folder name with matches marked.
    pub name_highlight: String,
    /// Indexed files anywhere under it.
    pub files: u64,
    /// Newest file mtime under it (Unix seconds).
    pub mtime: i64,
    /// Levels below its watch folder / organized root (1 = right under).
    pub depth: usize,
}

/// Most paths read for one query (folders are found from file paths).
const MAX_PATHS: i64 = 200_000;

pub fn search_folders(
    store: &Store,
    q: &Query,
    limit: usize,
    mark_start: &str,
    mark_end: &str,
) -> Result<Vec<FolderHit>, StoreError> {
    let terms: Vec<String> = q
        .terms
        .iter()
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .map(|t| t.to_lowercase())
        .collect();
    // File-only filters (ext:, type:, size:, dates) say nothing of folders.
    let file_filters = !q.exts.is_empty()
        || q.after.is_some()
        || q.before.is_some()
        || q.min_size.is_some()
        || q.max_size.is_some();
    if terms.is_empty() || file_filters || limit == 0 {
        return Ok(Vec::new());
    }
    // (0.21.1) Depth counts from the *outermost* registered root holding a
    // file: files Tidy moved one by one also register their own folder
    // (`정리/이미지/2026/02`) as a small root.
    let roots: Vec<PathBuf> = {
        let mut st = store.conn().prepare("SELECT path FROM roots")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| r.map(PathBuf::from))
            .collect::<Result<_, _>>()?
    };
    let outermost = |p: &Path| -> Option<&Path> {
        roots
            .iter()
            .filter(|r| p.starts_with(r))
            .min_by_key(|r| r.components().count())
            .map(PathBuf::as_path)
    };
    let mut sql = String::from("SELECT f.path, f.mtime FROM files f WHERE 1");
    let mut params: Vec<Value> = Vec::new();
    for t in &terms {
        sql.push_str(" AND instr(lower(f.path), ?) > 0");
        params.push(t.clone().into());
    }
    push_filters(q, &mut sql, &mut params)?;
    sql.push_str(" LIMIT ?");
    params.push(MAX_PATHS.into());

    let has_all = |name: &str| {
        let l = name.to_lowercase();
        terms.iter().all(|t| l.contains(t.as_str()))
    };
    let mut found: HashMap<PathBuf, (u64, i64, usize)> = HashMap::new();
    let mut stmt = store.conn().prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (path, mtime) = row?;
        let path = Path::new(&path);
        let (Some(parent), Some(root)) = (path.parent(), outermost(path)) else {
            continue;
        };
        for dir in parent.ancestors() {
            if dir == root || !dir.starts_with(root) {
                break;
            }
            let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !has_all(name) {
                continue;
            }
            let depth = dir
                .strip_prefix(root)
                .map(|p| p.components().count())
                .unwrap_or(0);
            let e = found.entry(dir.to_path_buf()).or_insert((0, mtime, depth));
            e.0 += 1;
            e.1 = e.1.max(mtime);
        }
    }
    let mut out: Vec<FolderHit> = found
        .into_iter()
        .map(|(path, (files, mtime, depth))| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            FolderHit {
                name_highlight: mark(&name, &terms, mark_start, mark_end),
                name,
                path,
                files,
                mtime,
                depth,
            }
        })
        .collect();
    // Shallow first (as for files), then the busiest, then the newest.
    out.sort_by(|a, b| {
        a.depth
            .cmp(&b.depth)
            .then(b.files.cmp(&a.files))
            .then(b.mtime.cmp(&a.mtime))
            .then(a.path.cmp(&b.path))
    });
    out.truncate(limit);
    Ok(out)
}

/// `name` with every (lower-case) term marked, case-insensitively.
fn mark(name: &str, terms: &[String], start: &str, end: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let needles: Vec<Vec<char>> = terms.iter().map(|t| t.chars().collect()).collect();
    let at = |i: usize, n: &[char]| {
        i + n.len() <= chars.len()
            && chars[i..i + n.len()]
                .iter()
                .zip(n)
                .all(|(c, n)| c.to_lowercase().eq(std::iter::once(*n)) || c == n)
    };
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some(n) = needles.iter().filter(|n| at(i, n)).max_by_key(|n| n.len()) {
            out.push_str(start);
            out.extend(&chars[i..i + n.len()]);
            out.push_str(end);
            i += n.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RootKind;
    use crate::store::{NewFile, TextStatus};

    fn root() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\정리")
        } else {
            PathBuf::from("/정리")
        }
    }

    fn store_at(paths: &[(&str, i64)]) -> Store {
        let s = Store::open_in_memory().unwrap();
        let root_id = s
            .upsert_root(&root(), RootKind::Local, false, true)
            .unwrap();
        for (rel, mtime) in paths {
            let path = rel.split('/').fold(root(), |p, c| p.join(c));
            s.upsert_file(
                &NewFile {
                    name: path.file_name().unwrap().to_string_lossy().into_owned(),
                    path,
                    root_id,
                    ext: None,
                    mime: None,
                    size: 1,
                    mtime: *mtime,
                    ctime: None,
                    hash: None,
                    text_status: TextStatus::None,
                    excerpt: None,
                    content: None,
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

    #[test]
    fn folders_by_name_shallow_first() {
        let s = store_at(&[
            ("가람/2026 사업계획/a.docx", 10),
            ("가람/2026 사업계획/b.xlsx", 30),
            ("사업자 서류/등록증.pdf", 20),
            ("사업자 서류/세부/c.pdf", 40),
            ("문서/사업자등록증.pdf", 50),
            ("사업/x.txt", 5),
        ]);
        let hits = search_folders(&s, &Query::parse("사업"), 10, "[", "]").unwrap();
        let got: Vec<(&str, u64, usize)> = hits
            .iter()
            .map(|h| (h.name.as_str(), h.files, h.depth))
            .collect();
        // The root itself and `문서` (only a file name matched) are not hits.
        assert_eq!(
            got,
            [
                ("사업자 서류", 2, 1),
                ("사업", 1, 1),
                ("2026 사업계획", 2, 2)
            ]
        );
        assert_eq!(hits[0].mtime, 40);
        assert_eq!(hits[0].name_highlight, "[사업]자 서류");
        // Every term must be in the folder's own name.
        let hits = search_folders(&s, &Query::parse("사업 2026"), 10, "[", "]").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "2026 사업계획");
        // File-only filters: no folders.
        assert!(
            search_folders(&s, &Query::parse("사업 ext:pdf"), 10, "[", "]")
                .unwrap()
                .is_empty()
        );
    }
}

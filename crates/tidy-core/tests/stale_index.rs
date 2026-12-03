//! (0.21.1) Files gone from the organized folder leave the index
//! (SPEC §14.33): the organize root is a full index job, and its walk also
//! drops rows of folders registered one file at a time (moves).

use std::fs;

use tidy_core::config::{Config, OrganizeMode, WatchRoot};
use tidy_core::index::{jobs_from_config, IndexOptions, Indexer};
use tidy_core::search::{search, search_folders, Query, SearchOptions};
use tidy_core::store::Store;

#[test]
fn organized_folder_is_rescanned_and_gone_files_leave() {
    let tmp = tempfile::tempdir().unwrap();
    let base = dunce::canonicalize(tmp.path()).unwrap();
    let desk = base.join("바탕 화면");
    let org = base.join("정리");
    let month = org.join("이미지").join("2026").join("02");
    fs::create_dir_all(&desk).unwrap();
    fs::create_dir_all(&month).unwrap();
    let mut cfg = Config::default();
    cfg.watches.push(WatchRoot {
        path: desk.clone(),
        mode: OrganizeMode::Collect,
        organize_root: Some(org.clone()),
        ..Default::default()
    });

    // The organized folder is a recursive job of its own.
    let jobs = jobs_from_config(&cfg, true);
    let job = jobs
        .iter()
        .find(|(p, _)| p == &org)
        .expect("organize root job");
    assert!(job.1.recursive && !job.1.watch);

    // A file Tidy moved in (indexed alone → its folder becomes a root).
    let store = Store::open(&base.join("tidy.db")).unwrap();
    let idx = Indexer::new(&store);
    let pic = month.join("모노 사업자등록증.jpg");
    fs::write(&pic, b"jpg").unwrap();
    idx.index_file(&pic, &IndexOptions::default()).unwrap();
    let keep = org.join("문서").join("사업자 사본.pdf");
    fs::create_dir_all(keep.parent().unwrap()).unwrap();
    fs::write(&keep, b"pdf").unwrap();
    idx.index_file(&keep, &IndexOptions::default()).unwrap();
    let found = |q: &str| -> Vec<String> {
        search(&store, &Query::parse(q), &SearchOptions::default())
            .unwrap()
            .into_iter()
            .map(|h| h.file.name)
            .collect()
    };
    assert_eq!(found("사업자").len(), 2);

    // The user deletes the month folder in Explorer, then Tidy rescans.
    fs::remove_dir_all(org.join("이미지")).unwrap();
    let report = idx.index_root(&org, &job.1, |_, _| {}).unwrap();
    assert_eq!(report.removed, 1, "{report:?}");
    assert_eq!(found("사업자"), ["사업자 사본.pdf"]);

    // Folder search counts depth from the organized folder, not from the
    // small per-folder roots.
    fs::create_dir_all(org.join("가람 사업자").join("2026")).unwrap();
    let f = org.join("가람 사업자").join("2026").join("x.txt");
    fs::write(&f, "x").unwrap();
    idx.index_file(&f, &IndexOptions::default()).unwrap();
    let dirs = search_folders(&store, &Query::parse("사업자"), 10, "[", "]").unwrap();
    assert_eq!(dirs.len(), 1);
    assert_eq!(dirs[0].name, "가람 사업자");
    assert_eq!(dirs[0].depth, 1);
}

use std::sync::Arc;

use notify::{event::CreateKind, event::ModifyKind, event::RemoveKind, Event, EventKind};
use ricegrep::admin::AdminToolset;
use tempfile::TempDir;

use super::*;

fn watch_args(paths: Vec<String>, clear_screen: bool) -> crate::WatchArgs {
    crate::WatchArgs {
        paths,
        timeout: None,
        debounce_secs: 2,
        clear_screen,
    }
}

fn repo() -> TempDir {
    let dir = tempfile::Builder::new()
        .prefix("rgwatch")
        .tempdir()
        .unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn watched_symbol() {}\n").unwrap();
    dir
}

fn event(kind: EventKind, paths: Vec<PathBuf>) -> Event {
    let mut event = Event::new(kind);
    event.paths = paths;
    event
}

fn index_doc_count(index_dir: &std::path::Path) -> usize {
    ricegrep::lexical::Bm25IndexHandle::open(index_dir)
        .unwrap()
        .document_count() as usize
}

#[test]
fn create_and_modify_events_only_track_existing_files() {
    let dir = repo();
    let file = dir.path().join("lib.rs");
    let missing = dir.path().join("gone.rs");
    let args = watch_args(vec![], false);
    let mut tracker = ChangeTracker::new();

    handle_watch_event(
        &mut tracker,
        &event(
            EventKind::Create(CreateKind::File),
            vec![file.clone(), missing.clone()],
        ),
        &args,
    );
    assert_eq!(tracker.change_count(), 1);

    handle_watch_event(
        &mut tracker,
        &event(
            EventKind::Modify(ModifyKind::Any),
            vec![missing.clone(), dir.path().to_path_buf()],
        ),
        &args,
    );
    assert_eq!(
        tracker.change_count(),
        1,
        "missing files and directories are ignored"
    );

    handle_watch_event(
        &mut tracker,
        &event(EventKind::Modify(ModifyKind::Any), vec![file.clone()]),
        &args,
    );
    assert_eq!(tracker.take_changes(), vec![file]);
}

#[test]
fn remove_events_are_tracked_even_when_the_file_is_gone() {
    let dir = repo();
    let missing = dir.path().join("deleted.rs");
    let mut tracker = ChangeTracker::new();
    handle_watch_event(
        &mut tracker,
        &event(EventKind::Remove(RemoveKind::File), vec![missing.clone()]),
        &watch_args(vec![], true),
    );
    assert_eq!(tracker.take_changes(), vec![missing]);
}

#[test]
fn access_events_are_ignored() {
    let dir = repo();
    let mut tracker = ChangeTracker::new();
    handle_watch_event(
        &mut tracker,
        &event(
            EventKind::Access(notify::event::AccessKind::Any),
            vec![dir.path().join("lib.rs")],
        ),
        &watch_args(vec![], false),
    );
    assert!(!tracker.has_changes());
}

#[tokio::test]
async fn update_index_with_no_changes_does_nothing() {
    let dir = repo();
    let index = tempfile::tempdir().unwrap();
    let toolset = Arc::new(AdminToolset::new(index.path().join("idx"), None));
    assert_eq!(
        update_index_for_changes(&toolset, dir.path(), &[])
            .await
            .unwrap(),
        0
    );
    assert!(!index.path().join("idx").exists());
    assert!(!dir.path().join(".ricegrep").exists());
}

#[tokio::test]
async fn update_index_reindexes_changed_files_and_records_metadata() {
    let dir = repo();
    let index = tempfile::tempdir().unwrap();
    let index_dir = index.path().join("idx");
    let toolset = Arc::new(AdminToolset::new(index_dir.clone(), None));
    let changed = vec![dir.path().join("lib.rs")];

    let count = update_index_for_changes(&toolset, dir.path(), &changed)
        .await
        .unwrap();
    assert_eq!(count, 1);
    assert!(index_doc_count(&index_dir) > 0);
    assert!(dir.path().join(".ricegrep/metadata.bin").exists());
    assert!(
        dir.path().join(".ricegrep/metadata.json").exists(),
        "gating store persists what it indexed"
    );

    let again = update_index_for_changes(&toolset, dir.path(), &changed)
        .await
        .unwrap();
    assert_eq!(again, 1, "unchanged files still report the batch size");
}

#[tokio::test]
async fn update_index_switches_to_full_reindex_for_large_batches() {
    let dir = repo();
    let mut changed = Vec::new();
    for n in 0..101 {
        let file = dir.path().join(format!("f{n}.rs"));
        std::fs::write(&file, format!("pub fn generated_{n}() {{}}\n")).unwrap();
        changed.push(file);
    }
    let index = tempfile::tempdir().unwrap();
    let index_dir = index.path().join("idx");
    let toolset = Arc::new(AdminToolset::new(index_dir.clone(), None));

    let count = update_index_for_changes(&toolset, dir.path(), &changed)
        .await
        .unwrap();
    assert_eq!(count, 101);
    assert!(index_doc_count(&index_dir) >= 102);
}

#[tokio::test]
async fn process_tracked_changes_drains_the_tracker_and_updates_the_index() {
    let dir = repo();
    let index = tempfile::tempdir().unwrap();
    let index_dir = index.path().join("idx");
    let toolset = Arc::new(AdminToolset::new(index_dir.clone(), None));
    let mut tracker = ChangeTracker::new();

    process_tracked_changes(&mut tracker, &toolset, dir.path()).await;
    assert!(!index_dir.exists(), "nothing tracked means nothing indexed");

    for n in 0..7 {
        let file = dir.path().join(format!("extra{n}.rs"));
        std::fs::write(&file, "pub fn extra() {}\n").unwrap();
        tracker.record_change(
            file,
            ricegrep::indexing_optimization::FileChangeKind::Create,
        );
    }
    process_tracked_changes(&mut tracker, &toolset, dir.path()).await;
    assert!(!tracker.has_changes());
    assert!(index_doc_count(&index_dir) >= 8);
}

#[tokio::test]
async fn process_tracked_changes_survives_indexing_failures() {
    let dir = repo();
    let blocker = tempfile::NamedTempFile::new().unwrap();
    let toolset = Arc::new(AdminToolset::new(blocker.path().join("idx"), None));
    let mut tracker = ChangeTracker::new();
    tracker.record_change(
        dir.path().join("lib.rs"),
        ricegrep::indexing_optimization::FileChangeKind::Modify,
    );
    process_tracked_changes(&mut tracker, &toolset, dir.path()).await;
    assert!(
        !tracker.has_changes(),
        "failed batches are dropped, not retried forever"
    );

    let err = update_index_for_changes(&toolset, dir.path(), &[dir.path().join("lib.rs")])
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Index update failed"), "{err}");
}

#[tokio::test]
async fn watch_loop_exits_immediately_on_shutdown_signal() {
    let dir = repo();
    let index = tempfile::tempdir().unwrap();
    let toolset = Arc::new(AdminToolset::new(index.path().join("idx"), None));
    let (tx, rx) = tokio::sync::broadcast::channel(1);
    tx.send(()).unwrap();
    run_watch_with_shutdown(
        watch_args(vec![dir.path().to_string_lossy().to_string()], false),
        rx,
        toolset,
        dir.path().to_path_buf(),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn watch_loop_reports_unwatchable_paths() {
    let dir = repo();
    let index = tempfile::tempdir().unwrap();
    let toolset = Arc::new(AdminToolset::new(index.path().join("idx"), None));
    let (_tx, rx) = tokio::sync::broadcast::channel(1);
    let err = run_watch_with_shutdown(
        watch_args(
            vec![dir.path().join("missing").to_string_lossy().to_string()],
            false,
        ),
        rx,
        toolset,
        dir.path().to_path_buf(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("Failed to watch path"), "{err}");
}

#[tokio::test]
async fn manager_shutdown_cancels_a_pending_watch_and_is_reusable() {
    let dir = repo();
    let index = tempfile::tempdir().unwrap();
    let mut manager = WatchManager::new();
    manager
        .shutdown()
        .await
        .expect("shutdown without start is fine");

    manager.start_with_index(
        watch_args(vec![dir.path().to_string_lossy().to_string()], false),
        index.path().join("idx"),
    );
    assert!(manager.handle.is_some());
    manager
        .shutdown()
        .await
        .expect("cancelled during start delay");
    assert!(manager.handle.is_none());
    assert!(!index.path().join("idx").exists());
}

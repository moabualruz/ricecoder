//! Git-backed snapshot behavior, using throwaway repositories in tempdirs.

use std::path::PathBuf;

use ricecoder_sessions::{SessionError, SnapshotManager, SnapshotPatch};
use tempfile::TempDir;

struct Fixture {
    _tmp: TempDir,
    work: PathBuf,
    mgr: SnapshotManager,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("project");
    std::fs::create_dir_all(&work).unwrap();
    let mgr = SnapshotManager::new(tmp.path().join("data"), "proj", &work, true);
    Fixture {
        _tmp: tmp,
        work,
        mgr,
    }
}

#[tokio::test]
async fn disabled_manager_is_inert() {
    let m = SnapshotManager::disabled();
    assert_eq!(m.track().await.unwrap(), None);
    let patch = m.patch("abc").await.unwrap();
    assert_eq!(patch.hash, "abc");
    assert!(patch.files.is_empty());
    assert_eq!(m.diff("abc").await.unwrap(), "");
    assert!(m.diff_full("a", "b").await.unwrap().is_empty());
    assert!(matches!(
        m.restore("abc").await,
        Err(SessionError::SnapshotDisabled)
    ));
    assert!(matches!(
        m.revert(&[]).await,
        Err(SessionError::SnapshotDisabled)
    ));
}

#[tokio::test]
async fn tracking_is_content_addressed() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "one").unwrap();
    let h1 = f.mgr.track().await.unwrap().unwrap();
    let again = f.mgr.track().await.unwrap().unwrap();
    assert_eq!(h1, again, "unchanged tree has the same hash");
    assert_eq!(h1.len(), 40);

    std::fs::write(f.work.join("a.txt"), "two").unwrap();
    let h2 = f.mgr.track().await.unwrap().unwrap();
    assert_ne!(h1, h2);
}

#[tokio::test]
async fn patch_lists_changed_and_new_files() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "one").unwrap();
    std::fs::write(f.work.join("b.txt"), "keep").unwrap();
    let h = f.mgr.track().await.unwrap().unwrap();

    let clean = f.mgr.patch(&h).await.unwrap();
    assert!(clean.files.is_empty());

    std::fs::write(f.work.join("a.txt"), "changed").unwrap();
    std::fs::write(f.work.join("c.txt"), "new").unwrap();
    let patch = f.mgr.patch(&h).await.unwrap();
    assert_eq!(patch.hash, h);
    let mut files = patch.files.clone();
    files.sort();
    assert_eq!(files, vec![f.work.join("a.txt"), f.work.join("c.txt")]);
}

#[tokio::test]
async fn diff_shows_unified_changes_since_the_snapshot() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "alpha\n").unwrap();
    let h = f.mgr.track().await.unwrap().unwrap();
    assert_eq!(f.mgr.diff(&h).await.unwrap(), "");

    std::fs::write(f.work.join("a.txt"), "beta\n").unwrap();
    let diff = f.mgr.diff(&h).await.unwrap();
    assert!(diff.contains("-alpha"), "{diff}");
    assert!(diff.contains("+beta"), "{diff}");
}

#[tokio::test]
async fn diff_against_an_unknown_hash_is_empty() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "x").unwrap();
    f.mgr.track().await.unwrap();
    let bogus = "0123456789012345678901234567890123456789";
    assert_eq!(f.mgr.diff(bogus).await.unwrap(), "");
    assert!(f.mgr.diff_full(bogus, bogus).await.unwrap().is_empty());
    assert!(f.mgr.patch(bogus).await.unwrap().files.is_empty());
}

#[tokio::test]
async fn diff_full_reports_before_after_and_line_counts() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "l1\nl2\n").unwrap();
    std::fs::write(f.work.join("gone.txt"), "bye\n").unwrap();
    let h1 = f.mgr.track().await.unwrap().unwrap();

    std::fs::write(f.work.join("a.txt"), "l1\nl2\nl3\nl4\n").unwrap();
    std::fs::write(f.work.join("fresh.txt"), "hello\n").unwrap();
    std::fs::remove_file(f.work.join("gone.txt")).unwrap();
    let h2 = f.mgr.track().await.unwrap().unwrap();

    let mut diffs = f.mgr.diff_full(&h1, &h2).await.unwrap();
    diffs.sort_by(|a, b| a.file.cmp(&b.file));
    assert_eq!(diffs.len(), 3);

    let a = &diffs[0];
    assert_eq!(a.file, PathBuf::from("a.txt"));
    assert_eq!(a.before, "l1\nl2\n");
    assert_eq!(a.after, "l1\nl2\nl3\nl4\n");
    assert_eq!((a.additions, a.deletions), (2, 0));

    let fresh = &diffs[1];
    assert_eq!(fresh.file, PathBuf::from("fresh.txt"));
    assert_eq!(fresh.before, "");
    assert_eq!(fresh.after, "hello\n");
    assert_eq!((fresh.additions, fresh.deletions), (1, 0));

    let gone = &diffs[2];
    assert_eq!(gone.file, PathBuf::from("gone.txt"));
    assert_eq!(gone.before, "bye\n");
    assert_eq!(gone.after, "");
    assert_eq!((gone.additions, gone.deletions), (0, 1));
}

#[tokio::test]
async fn diff_full_skips_content_of_binary_files() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "x\n").unwrap();
    let h1 = f.mgr.track().await.unwrap().unwrap();
    std::fs::write(f.work.join("blob.bin"), [0u8, 159, 146, 150, 0, 1, 2]).unwrap();
    let h2 = f.mgr.track().await.unwrap().unwrap();

    let diffs = f.mgr.diff_full(&h1, &h2).await.unwrap();
    assert_eq!(diffs.len(), 1);
    assert_eq!(diffs[0].file, PathBuf::from("blob.bin"));
    assert_eq!(
        (diffs[0].before.as_str(), diffs[0].after.as_str()),
        ("", "")
    );
    assert_eq!((diffs[0].additions, diffs[0].deletions), (0, 0));
}

#[tokio::test]
async fn restore_rewrites_files_to_the_snapshot_content() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "original").unwrap();
    let h = f.mgr.track().await.unwrap().unwrap();

    std::fs::write(f.work.join("a.txt"), "damaged").unwrap();
    f.mgr.restore(&h).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(f.work.join("a.txt")).unwrap(),
        "original"
    );
}

#[tokio::test]
async fn restore_of_unknown_hash_fails_with_snapshot_error() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "x").unwrap();
    f.mgr.track().await.unwrap();
    let err = f
        .mgr
        .restore("0123456789012345678901234567890123456789")
        .await
        .unwrap_err();
    assert!(matches!(err, SessionError::SnapshotFailed(m) if m.contains("read-tree")));
}

#[tokio::test]
async fn revert_restores_modified_files_and_deletes_files_created_later() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "original").unwrap();
    let h = f.mgr.track().await.unwrap().unwrap();

    std::fs::write(f.work.join("a.txt"), "modified").unwrap();
    std::fs::write(f.work.join("new.txt"), "created later").unwrap();
    let patch = f.mgr.patch(&h).await.unwrap();
    assert_eq!(patch.files.len(), 2);

    f.mgr.revert(&[patch]).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(f.work.join("a.txt")).unwrap(),
        "original"
    );
    assert!(!f.work.join("new.txt").exists());
}

#[tokio::test]
async fn revert_handles_each_file_once_and_tolerates_empty_patches() {
    let f = fixture();
    std::fs::write(f.work.join("a.txt"), "original").unwrap();
    let h = f.mgr.track().await.unwrap().unwrap();
    std::fs::write(f.work.join("a.txt"), "modified").unwrap();
    let patch = f.mgr.patch(&h).await.unwrap();
    let twice = vec![
        patch.clone(),
        SnapshotPatch {
            hash: h.clone(),
            files: vec![],
        },
        patch,
    ];
    f.mgr.revert(&twice).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(f.work.join("a.txt")).unwrap(),
        "original"
    );
}

//! GitIntegration::review_changes must report real hunks and line counts

use std::fs;

use git2::{Repository, Signature};
use ricecoder_files::{DiffLine, GitIntegration};
use tempfile::TempDir;

fn commit_all(repo: &Repository, message: &str) {
    let mut index = repo.index().unwrap();
    index
        .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
        .unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let sig = Signature::now("t", "t@example.com").unwrap();
    let parents: Vec<_> = repo
        .head()
        .ok()
        .and_then(|h| h.peel_to_commit().ok())
        .into_iter()
        .collect();
    let parent_refs: Vec<_> = parents.iter().collect();
    repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parent_refs)
        .unwrap();
}

#[test]
fn review_changes_reports_hunks_and_counts() {
    let dir = TempDir::new().unwrap();
    let repo = Repository::init(dir.path()).unwrap();
    let file = dir.path().join("a.txt");
    fs::write(&file, "one\ntwo\nthree\n").unwrap();
    commit_all(&repo, "init");

    fs::write(&file, "one\nTWO\nthree\nfour\n").unwrap();
    let mut index = repo.index().unwrap();
    index.add_path(std::path::Path::new("a.txt")).unwrap();
    index.write().unwrap();

    let diffs = GitIntegration::review_changes(dir.path()).unwrap();

    assert_eq!(diffs.len(), 1);
    let diff = &diffs[0];
    assert_eq!(diff.path, std::path::PathBuf::from("a.txt"));
    assert_eq!(diff.stats.additions, 2);
    assert_eq!(diff.stats.deletions, 1);
    assert_eq!(diff.stats.files_changed, 1);
    assert!(!diff.hunks.is_empty());

    let lines: Vec<&DiffLine> = diff.hunks.iter().flat_map(|h| &h.lines).collect();
    assert!(lines
        .iter()
        .any(|l| matches!(l, DiffLine::Removed(s) if s == "two")));
    assert!(lines
        .iter()
        .any(|l| matches!(l, DiffLine::Added(s) if s == "TWO")));
    assert!(lines
        .iter()
        .any(|l| matches!(l, DiffLine::Added(s) if s == "four")));
    assert_eq!(diff.hunks[0].old_start, 1);
    assert_eq!(diff.hunks[0].new_start, 1);
}

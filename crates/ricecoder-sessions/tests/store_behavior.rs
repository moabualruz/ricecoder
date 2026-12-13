//! Persistence behavior of `SessionStore`, always against tempdirs.

use std::{fs, path::Path, time::Duration};

use chrono::Utc;
use ricecoder_sessions::{
    GarbageCollectionConfig, Message, MessageRole, Session, SessionContext, SessionError,
    SessionMode, SessionStore,
};
use tempfile::TempDir;

fn session(name: &str) -> Session {
    let mut s = Session::new(
        name.into(),
        SessionContext::new("p".into(), "m".into(), SessionMode::Code),
    );
    s.history.push(Message::new(
        MessageRole::User,
        format!("hello from {name}"),
    ));
    s
}

fn store() -> (TempDir, SessionStore) {
    let tmp = tempfile::tempdir().unwrap();
    let store =
        SessionStore::with_dirs(tmp.path().join("sessions"), tmp.path().join("archive")).unwrap();
    (tmp, store)
}

#[tokio::test]
async fn with_dirs_creates_the_directories() {
    let (tmp, store) = store();
    assert!(store.sessions_dir().is_dir());
    assert!(store.archive_dir().is_dir());
    assert!(tmp.path().join("backup").is_dir());
    assert_eq!(store.sessions_dir(), tmp.path().join("sessions"));
    assert_eq!(store.archive_dir(), tmp.path().join("archive"));
}

#[tokio::test]
async fn save_then_load_round_trips_the_session() {
    let (_tmp, store) = store();
    let s = session("one");
    assert!(!store.exists(&s.id));
    store.save(&s).await.unwrap();
    assert!(store.exists(&s.id));

    let loaded = store.load(&s.id).await.unwrap();
    assert_eq!(loaded.id, s.id);
    assert_eq!(loaded.name, "one");
    assert_eq!(loaded.history[0].content(), "hello from one");
    assert_eq!(loaded.context.model, "m");
}

#[tokio::test]
async fn saved_file_is_plain_json_named_after_the_id() {
    let (_tmp, store) = store();
    let s = session("plain");
    store.save(&s).await.unwrap();
    let raw = fs::read_to_string(store.sessions_dir().join(format!("{}.json", s.id))).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["name"], "plain");
}

#[tokio::test]
async fn save_overwrites_an_existing_session() {
    let (_tmp, store) = store();
    let mut s = session("v1");
    store.save(&s).await.unwrap();
    s.name = "v2".into();
    store.save(&s).await.unwrap();
    assert_eq!(store.load(&s.id).await.unwrap().name, "v2");
    assert_eq!(store.list().await.unwrap().len(), 1);
}

#[tokio::test]
async fn load_missing_session_is_not_found() {
    let (_tmp, store) = store();
    let err = store.load("nope").await.unwrap_err();
    assert!(matches!(err, SessionError::NotFound(msg) if msg.contains("nope")));
}

#[tokio::test]
async fn load_corrupt_file_is_an_error() {
    let (_tmp, store) = store();
    fs::write(store.sessions_dir().join("bad.json"), "{not json").unwrap();
    assert!(store.load("bad").await.is_err());
}

#[tokio::test]
async fn list_returns_sessions_and_skips_junk() {
    let (_tmp, store) = store();
    let a = session("a");
    let b = session("b");
    store.save(&a).await.unwrap();
    store.save(&b).await.unwrap();
    fs::write(store.sessions_dir().join("corrupt.json"), "garbage").unwrap();
    fs::write(store.sessions_dir().join("notes.txt"), "ignore me").unwrap();
    fs::create_dir(store.sessions_dir().join("nested.json")).unwrap();

    let mut names: Vec<String> = store
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.name)
        .collect();
    names.sort();
    assert_eq!(names, vec!["a", "b"]);
}

#[tokio::test]
async fn list_on_empty_store_is_empty() {
    let (_tmp, store) = store();
    assert!(store.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn export_writes_plain_json_even_when_store_is_encrypted() {
    let (tmp, mut store) = store();
    store.enable_encryption("hunter2-password").unwrap();
    let s = session("secret");
    store.save(&s).await.unwrap();

    let raw = fs::read_to_string(store.sessions_dir().join(format!("{}.json", s.id))).unwrap();
    assert!(!raw.contains("hello from secret"), "ciphertext expected");

    let out = tmp.path().join("export.json");
    store.export(&s.id, &out).await.unwrap();
    let exported: Session = serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(exported.history[0].content(), "hello from secret");
}

#[tokio::test]
async fn export_of_missing_session_fails_without_writing() {
    let (tmp, store) = store();
    let out = tmp.path().join("out.json");
    assert!(matches!(
        store.export("missing", &out).await,
        Err(SessionError::NotFound(_))
    ));
    assert!(!out.exists());
}

#[tokio::test]
async fn delete_moves_the_session_to_the_archive() {
    let (_tmp, store) = store();
    let s = session("gone");
    store.save(&s).await.unwrap();
    store.delete(&s.id).await.unwrap();
    assert!(!store.exists(&s.id));
    let archived = store.archive_dir().join(format!("{}.json", s.id));
    assert!(archived.is_file());
    let back: Session = serde_json::from_str(&fs::read_to_string(archived).unwrap()).unwrap();
    assert_eq!(back.id, s.id);
    assert!(matches!(
        store.load(&s.id).await,
        Err(SessionError::NotFound(_))
    ));
}

#[tokio::test]
async fn delete_missing_session_is_not_found() {
    let (_tmp, store) = store();
    assert!(matches!(
        store.delete("ghost").await,
        Err(SessionError::NotFound(msg)) if msg.contains("ghost")
    ));
}

#[tokio::test]
async fn standard_encryption_round_trips_and_hides_plaintext() {
    let (_tmp, mut store) = store();
    store.enable_encryption("correct horse battery").unwrap();
    let s = session("enc");
    store.save(&s).await.unwrap();
    let raw = fs::read_to_string(store.sessions_dir().join(format!("{}.json", s.id))).unwrap();
    assert!(!raw.contains("hello from enc"));
    let loaded = store.load(&s.id).await.unwrap();
    assert_eq!(loaded.history[0].content(), "hello from enc");
}

#[tokio::test]
async fn enterprise_encryption_round_trips_with_wrapped_customer_key() {
    let (_tmp, mut store) = store();
    store
        .enable_enterprise_encryption("enterprise-password")
        .unwrap();
    let s = session("ent");
    store.save(&s).await.unwrap();
    let raw = fs::read_to_string(store.sessions_dir().join(format!("{}.json", s.id))).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert!(v.get("encrypted_session").is_some());
    assert!(v.get("encrypted_key").is_some());
    assert!(!raw.contains("hello from ent"));
    let loaded = store.load(&s.id).await.unwrap();
    assert_eq!(loaded.name, "ent");
}

#[tokio::test]
async fn encrypted_sessions_are_not_listed_as_plain_json() {
    let (_tmp, mut store) = store();
    store.enable_encryption("pw-for-list-test").unwrap();
    store.save(&session("hidden")).await.unwrap();
    assert!(store.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn loading_an_encrypted_file_with_a_plain_store_fails() {
    let (tmp, mut enc) = store();
    enc.enable_encryption("pw-one-for-test").unwrap();
    let s = session("x");
    enc.save(&s).await.unwrap();
    let plain =
        SessionStore::with_dirs(tmp.path().join("sessions"), tmp.path().join("archive")).unwrap();
    assert!(plain.load(&s.id).await.is_err());
}

fn backdate(path: &Path) {
    let f = fs::File::options().write(true).open(path).unwrap();
    f.set_modified(std::time::SystemTime::now() - Duration::from_secs(10 * 24 * 3600))
        .unwrap();
}

#[tokio::test]
async fn cleanup_old_sessions_archives_only_aged_files() {
    let (_tmp, store) = store();
    let old = session("old");
    let fresh = session("fresh");
    store.save(&old).await.unwrap();
    store.save(&fresh).await.unwrap();
    backdate(&store.sessions_dir().join(format!("{}.json", old.id)));

    let cleaned = store
        .cleanup_old_sessions(Duration::from_secs(24 * 3600))
        .await
        .unwrap();
    assert_eq!(cleaned, 1);
    assert!(!store.exists(&old.id));
    assert!(store.exists(&fresh.id));
    assert!(store
        .archive_dir()
        .join(format!("{}.json", old.id))
        .is_file());
}

#[tokio::test]
async fn cleanup_stale_sessions_uses_updated_at_and_removes_corrupt_files() {
    let (_tmp, store) = store();
    let mut stale = session("stale");
    stale.updated_at = Utc::now() - chrono::Duration::days(30);
    let fresh = session("fresh");
    store.save(&stale).await.unwrap();
    store.save(&fresh).await.unwrap();
    fs::write(store.sessions_dir().join("corrupt.json"), "###").unwrap();

    let cleaned = store
        .cleanup_stale_sessions(Duration::from_secs(7 * 24 * 3600))
        .await
        .unwrap();
    assert_eq!(cleaned, 2, "one stale session plus one corrupt file");
    assert!(!store.exists(&stale.id));
    assert!(store.exists(&fresh.id));
    assert!(!store.sessions_dir().join("corrupt.json").exists());
}

#[tokio::test]
async fn garbage_collect_reports_counts_and_sizes() {
    let (_tmp, store) = store();
    let old = session("old");
    let stale = {
        let mut s = session("stale");
        s.updated_at = Utc::now() - chrono::Duration::days(60);
        s
    };
    let keep = session("keep");
    for s in [&old, &stale, &keep] {
        store.save(s).await.unwrap();
    }
    backdate(&store.sessions_dir().join(format!("{}.json", old.id)));
    let ancient = store.archive_dir().join("ancient.json");
    fs::write(&ancient, "{}").unwrap();
    f_backdate_days(&ancient, 200);
    fs::write(store.archive_dir().join("recent.json"), "{}").unwrap();

    let cfg = GarbageCollectionConfig {
        max_session_age: Some(Duration::from_secs(5 * 24 * 3600)),
        stale_session_threshold: Some(Duration::from_secs(7 * 24 * 3600)),
        max_archive_age: Some(Duration::from_secs(90 * 24 * 3600)),
    };
    let result = store.garbage_collect(&cfg).await.unwrap();
    assert_eq!(result.old_sessions_cleaned, 1);
    assert_eq!(result.stale_sessions_cleaned, 1);
    assert_eq!(result.archive_files_cleaned, 1);
    assert_eq!(result.current_session_count, 1);
    // archived: old, stale, recent
    assert_eq!(result.current_archive_count, 3);
    assert!(result.total_size_bytes > 0);
    assert!(!ancient.exists());
}

fn f_backdate_days(path: &Path, days: u64) {
    let f = fs::File::options().write(true).open(path).unwrap();
    f.set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 24 * 3600))
        .unwrap();
}

#[tokio::test]
async fn garbage_collect_with_empty_config_only_measures() {
    let (_tmp, store) = store();
    store.save(&session("a")).await.unwrap();
    let cfg = GarbageCollectionConfig {
        max_session_age: None,
        stale_session_threshold: None,
        max_archive_age: None,
    };
    let result = store.garbage_collect(&cfg).await.unwrap();
    assert_eq!(result.old_sessions_cleaned, 0);
    assert_eq!(result.stale_sessions_cleaned, 0);
    assert_eq!(result.archive_files_cleaned, 0);
    assert_eq!(result.current_session_count, 1);
}

#[test]
fn default_gc_config_uses_30_7_and_90_days() {
    let cfg = GarbageCollectionConfig::default();
    assert_eq!(cfg.max_session_age, Some(Duration::from_secs(30 * 86400)));
    assert_eq!(
        cfg.stale_session_threshold,
        Some(Duration::from_secs(7 * 86400))
    );
    assert_eq!(cfg.max_archive_age, Some(Duration::from_secs(90 * 86400)));
}

#[tokio::test]
async fn backup_and_restore_round_trip_without_encryption() {
    let (_tmp, store) = store();
    let a = session("alpha");
    let b = session("beta");
    store.save(&a).await.unwrap();
    store.save(&b).await.unwrap();
    store.delete(&b.id).await.unwrap();

    let backup = store.create_enterprise_backup("nightly").await.unwrap();
    assert!(backup.is_file());

    fs::remove_file(store.sessions_dir().join(format!("{}.json", a.id))).unwrap();
    fs::remove_file(store.archive_dir().join(format!("{}.json", b.id))).unwrap();
    assert!(!store.exists(&a.id));

    let restored = store
        .restore_enterprise_backup(&backup, None)
        .await
        .unwrap();
    assert!(restored > 0);
    assert_eq!(store.load(&a.id).await.unwrap().name, "alpha");
    assert!(store.archive_dir().join(format!("{}.json", b.id)).is_file());
}

#[tokio::test]
async fn encrypted_backup_is_not_a_tarball_and_restores_with_the_key() {
    let (_tmp, mut store) = store();
    store.enable_encryption("backup-password-1").unwrap();
    let s = session("vault");
    store.save(&s).await.unwrap();

    let backup = store.create_enterprise_backup("enc1").await.unwrap();
    let raw = fs::read(&backup).unwrap();
    assert!(!raw.starts_with(&[0x1f, 0x8b]), "must not be raw gzip");
    assert!(!store.backup_dir_has("enc1.tar.gz"), "temp tarball removed");

    fs::remove_file(store.sessions_dir().join(format!("{}.json", s.id))).unwrap();
    store
        .restore_enterprise_backup(&backup, Some("backup-password-1"))
        .await
        .unwrap();
    assert_eq!(store.load(&s.id).await.unwrap().name, "vault");
}

trait BackupDirExt {
    fn backup_dir_has(&self, name: &str) -> bool;
}

impl BackupDirExt for SessionStore {
    fn backup_dir_has(&self, name: &str) -> bool {
        self.sessions_dir()
            .parent()
            .unwrap()
            .join("backup")
            .join(name)
            .exists()
    }
}

#[tokio::test]
async fn restore_from_missing_or_garbage_backup_fails() {
    let (tmp, store) = store();
    let missing = tmp.path().join("nope.tar.gz");
    assert!(store
        .restore_enterprise_backup(&missing, None)
        .await
        .is_err());
    let garbage = tmp.path().join("garbage.tar.gz");
    fs::write(&garbage, "not a tarball").unwrap();
    assert!(matches!(
        store.restore_enterprise_backup(&garbage, None).await,
        Err(SessionError::StorageError(msg)) if msg.contains("extract")
    ));
}

#[tokio::test]
async fn restore_with_wrong_key_is_rejected() {
    let (tmp, mut store) = store();
    store.enable_encryption("right-password-1").unwrap();
    store.save(&session("s")).await.unwrap();
    let backup = store.create_enterprise_backup("wk").await.unwrap();

    let mut other = SessionStore::with_dirs(tmp.path().join("s2"), tmp.path().join("a2")).unwrap();
    other.enable_encryption("different-password").unwrap();
    assert!(other
        .restore_enterprise_backup(&backup, None)
        .await
        .is_err());
}

#[tokio::test]
async fn list_backups_reports_each_backup_newest_first() {
    let (_tmp, mut store) = store();
    store.enable_encryption("list-backup-pw1").unwrap();
    store.save(&session("s")).await.unwrap();
    let first = store.create_enterprise_backup("first").await.unwrap();
    let second = store.create_enterprise_backup("second").await.unwrap();
    f_backdate_days(&first, 2);

    let backups = store.list_enterprise_backups().unwrap();
    assert_eq!(backups.len(), 2);
    assert_eq!(backups[0].path, second);
    assert_eq!(backups[1].path, first);
    assert!(backups.iter().all(|b| b.encrypted && b.size_bytes > 0));
    assert!(backups[0].id.starts_with("second"));
}

#[tokio::test]
async fn list_backups_recognises_plain_tarballs_as_unencrypted() {
    let (tmp, store) = store();
    fs::write(tmp.path().join("backup").join("manual.tar.gz"), "x").unwrap();
    fs::write(tmp.path().join("backup").join("readme.txt"), "x").unwrap();
    let backups = store.list_enterprise_backups().unwrap();
    assert_eq!(backups.len(), 1);
    assert!(!backups[0].encrypted);
    assert_eq!(backups[0].size_bytes, 1);
}

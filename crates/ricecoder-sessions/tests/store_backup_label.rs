//! Backup labelling of `SessionStore`.

use std::fs;

use ricecoder_sessions::{Session, SessionContext, SessionMode, SessionStore};

#[tokio::test]
async fn unencrypted_backup_is_not_reported_as_encrypted() {
    let tmp = tempfile::tempdir().unwrap();
    let store =
        SessionStore::with_dirs(tmp.path().join("sessions"), tmp.path().join("archive")).unwrap();
    let session = Session::new(
        "plain".into(),
        SessionContext::new("p".into(), "m".into(), SessionMode::Chat),
    );
    store.save(&session).await.unwrap();
    let path = store.create_enterprise_backup("plain1").await.unwrap();
    let raw = fs::read(&path).unwrap();
    assert!(raw.starts_with(&[0x1f, 0x8b]), "unencrypted backup is gzip");

    let backups = store.list_enterprise_backups().unwrap();
    assert_eq!(backups.len(), 1);
    assert!(
        !backups[0].encrypted,
        "a plain gzip backup must not be labelled encrypted"
    );
    assert_eq!(backups[0].id, "plain1");
}
